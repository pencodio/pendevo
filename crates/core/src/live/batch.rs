//! Gathering changes into batches and deciding what each batch tells the pages (roadmap 43.3,
//! design updates BX 1 and 10).
//!
//! Changes are gathered until the folder has been quiet for [`QUIET`]; a batch is sent at the
//! latest [`CAP`] after its first change. A batch with a reload file, or a full buffer, reloads
//! once; otherwise its stylesheets swap in. The [`LoopGuard`] leaves out a file that a page
//! writes each time it loads. Every function takes the time as an argument, so tests run on a
//! made-up clock.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::changes::{ChangeKind, WatchedProject};

/// How long the folder must be quiet before a batch is sent (owner's decision 5).
pub const QUIET: Duration = Duration::from_millis(200);

/// The longest a batch waits after its first change, so a build that writes for long still
/// updates the page (owner's decision 5).
pub const CAP: Duration = Duration::from_secs(2);

/// In how many reload batches in a row a file must be before it is left out (BX 10).
pub const LOOP_BATCHES: u32 = 5;

/// A reload batch counts toward the loop guard only when its first change came less than this
/// after the reload before (BX 10).
pub const LOOP_GAP: Duration = Duration::from_secs(2);

/// One change the watch saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A file that counts changed.
    File { path: PathBuf, kind: ChangeKind },
    /// Windows reported a full buffer: something changed, but not what.
    FullBuffer,
}

/// The changes of one batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    /// The changed stylesheets, each once.
    pub css: Vec<PathBuf>,
    /// The changed files that reload the page, each once.
    pub reload: Vec<PathBuf>,
    /// Windows reported a full buffer during the batch.
    pub full_buffer: bool,
    /// When the batch's first change came.
    pub first: Instant,
}

impl Batch {
    /// Returns an empty batch.
    ///
    /// * `first` - when its first change came.
    fn new(first: Instant) -> Batch {
        Batch {
            css: Vec::new(),
            reload: Vec::new(),
            full_buffer: false,
            first,
        }
    }

    /// Adds a change, leaving out a file that is in the batch already.
    ///
    /// * `change` - the change.
    fn add(&mut self, change: Change) {
        match change {
            Change::FullBuffer => self.full_buffer = true,
            Change::File { path, kind } => {
                let list = match kind {
                    ChangeKind::Css => &mut self.css,
                    ChangeKind::Reload => &mut self.reload,
                };
                let key = path_key(&path);
                if !list.iter().any(|found| path_key(found) == key) {
                    list.push(path);
                }
            }
        }
    }
}

/// Gathers changes into batches.
#[derive(Debug, Default)]
pub struct Batcher {
    /// The batch being gathered.
    pending: Option<Batch>,
    /// When the last change came.
    last: Option<Instant>,
}

impl Batcher {
    /// Returns a batcher with nothing gathered.
    pub fn new() -> Batcher {
        Batcher::default()
    }

    /// Adds a change; the quiet time starts again.
    ///
    /// * `change` - the change.
    /// * `now` - when it came.
    pub fn add(&mut self, change: Change, now: Instant) {
        let batch = self.pending.get_or_insert_with(|| Batch::new(now));
        batch.add(change);
        self.last = Some(now);
    }

    /// Returns when the gathered batch is due: [`QUIET`] after the last change, at the latest
    /// [`CAP`] after the first. `None` while nothing is gathered.
    pub fn deadline(&self) -> Option<Instant> {
        let batch = self.pending.as_ref()?;
        let last = self.last.unwrap_or(batch.first);
        let quiet_end = last + QUIET;
        let cap_end = batch.first + CAP;
        Some(quiet_end.min(cap_end))
    }

    /// Takes the gathered batch when it is due.
    ///
    /// * `now` - the time now.
    ///
    /// Returns the batch, or `None` when nothing is gathered or it is not due yet.
    pub fn take_due(&mut self, now: Instant) -> Option<Batch> {
        let deadline = self.deadline()?;
        if now < deadline {
            return None;
        }
        self.last = None;
        self.pending.take()
    }
}

/// Leaves out a file that a page writes each time it loads (BX 10): one in
/// [`LOOP_BATCHES`] reload batches in a row, each less than [`LOOP_GAP`] after the reload
/// before, is left out until the project starts again.
#[derive(Debug)]
pub struct LoopGuard {
    /// When the last reload batch was sent.
    last_reload: Option<Instant>,
    /// How many reload batches in a row each file was in, by [`path_key`].
    streaks: HashMap<String, u32>,
    /// The files left out, by [`path_key`]; kept by the engine for the project's run.
    ignored: Arc<Mutex<HashSet<String>>>,
}

impl LoopGuard {
    /// Returns a guard that adds the files it leaves out to a set.
    ///
    /// * `ignored` - the files left out in this run of the project.
    pub fn new(ignored: Arc<Mutex<HashSet<String>>>) -> LoopGuard {
        LoopGuard {
            last_reload: None,
            streaks: HashMap::new(),
            ignored,
        }
    }

    /// Returns whether a file is left out.
    ///
    /// * `path` - the file.
    pub fn is_ignored(&self, path: &Path) -> bool {
        crate::sync::lock(&self.ignored).contains(&path_key(path))
    }

    /// Counts a reload batch that was sent.
    ///
    /// * `files` - its reload files, without those left out.
    /// * `first` - when its first change came.
    /// * `sent` - when it was sent.
    ///
    /// Returns the files left out from now on.
    pub fn after_reload(
        &mut self,
        files: &[PathBuf],
        first: Instant,
        sent: Instant,
    ) -> Vec<PathBuf> {
        let close = self
            .last_reload
            .is_some_and(|before| first.saturating_duration_since(before) < LOOP_GAP);
        let mut streaks = HashMap::new();
        let mut left_out = Vec::new();
        for file in files {
            let key = path_key(file);
            let before = if close {
                self.streaks.get(&key).copied().unwrap_or(0)
            } else {
                0
            };
            let count = before + 1;
            if count >= LOOP_BATCHES {
                crate::sync::lock(&self.ignored).insert(key);
                left_out.push(file.clone());
            } else {
                streaks.insert(key, count);
            }
        }
        self.streaks = streaks;
        self.last_reload = Some(sent);
        left_out
    }
}

/// What one batch tells the pages, and the files the loop guard left out after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The `change` event to send: the URL paths of the stylesheets to swap (empty: every
    /// stylesheet) and whether the page reloads instead; `None` when nothing is sent.
    pub change: Option<(Vec<String>, bool)>,
    /// The files left out from now on, for the notice.
    pub left_out: Vec<PathBuf>,
}

/// Decides what a batch tells the pages: a reload when it has a reload file that is not left
/// out, or a full buffer; else a swap of its stylesheets. A stylesheet outside the web root has
/// no URL, so then every stylesheet is fetched again.
///
/// * `project` - the watched project.
/// * `batch` - the batch.
/// * `guard` - the project's loop guard.
/// * `now` - when the batch is sent.
///
/// Returns the outcome.
pub fn settle(
    project: &WatchedProject,
    batch: &Batch,
    guard: &mut LoopGuard,
    now: Instant,
) -> Outcome {
    let reload: Vec<PathBuf> = batch
        .reload
        .iter()
        .filter(|path| !guard.is_ignored(path))
        .cloned()
        .collect();
    if batch.full_buffer || !reload.is_empty() {
        let left_out = guard.after_reload(&reload, batch.first, now);
        return Outcome {
            change: Some((Vec::new(), true)),
            left_out,
        };
    }
    if batch.css.is_empty() {
        return Outcome {
            change: None,
            left_out: Vec::new(),
        };
    }
    let mut urls = Vec::new();
    for path in &batch.css {
        match project.url_path(path) {
            Some(url) => urls.push(url),
            None => {
                urls.clear();
                break;
            }
        }
    }
    Outcome {
        change: Some((urls, false)),
        left_out: Vec::new(),
    }
}

/// Returns the key a file is known by: its path in lower case with `\` between the parts, as
/// Windows compares paths.
///
/// * `path` - the file.
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase().replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a time some milliseconds after a start of the made-up clock.
    ///
    /// * `start` - the start.
    /// * `millis` - how long after it.
    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    /// A changed file of the theme.
    ///
    /// * `name` - its name.
    /// * `kind` - what it does.
    fn file(name: &str, kind: ChangeKind) -> Change {
        Change::File {
            path: PathBuf::from(format!("D:\\www\\blog-wp\\wp-content\\themes\\x\\{name}")),
            kind,
        }
    }

    /// A WordPress project at `D:\www\blog-wp`.
    fn wordpress() -> WatchedProject {
        WatchedProject {
            name: "blog-wp".to_owned(),
            folder: PathBuf::from("D:\\www\\blog-wp"),
            web_root: PathBuf::from("D:\\www\\blog-wp"),
        }
    }

    /// A loop guard with an empty set of files left out.
    fn guard() -> LoopGuard {
        LoopGuard::new(Arc::new(Mutex::new(HashSet::new())))
    }

    #[test]
    fn a_batch_waits_for_200_ms_of_quiet() {
        let zero = Instant::now();
        let mut batcher = Batcher::new();
        assert_eq!(batcher.deadline(), None);
        assert!(batcher.take_due(at(zero, 5000)).is_none());

        batcher.add(file("style.css", ChangeKind::Css), zero);
        assert_eq!(batcher.deadline(), Some(at(zero, 200)));
        assert!(batcher.take_due(at(zero, 150)).is_none());
        // Each change starts the quiet time again.
        batcher.add(file("other.css", ChangeKind::Css), at(zero, 150));
        assert!(batcher.take_due(at(zero, 200)).is_none());
        assert_eq!(batcher.deadline(), Some(at(zero, 350)));
        let batch = batcher
            .take_due(at(zero, 350))
            .expect("due after the quiet");
        assert_eq!(batch.css.len(), 2);
        assert_eq!(batch.first, zero);
        assert_eq!(batcher.deadline(), None, "nothing is gathered any more");
    }

    #[test]
    fn a_long_build_is_sent_2_s_after_its_first_change() {
        let zero = Instant::now();
        let mut batcher = Batcher::new();
        let mut millis = 0;
        while millis < 1900 {
            batcher.add(file("style.css", ChangeKind::Css), at(zero, millis));
            millis += 100;
        }
        assert_eq!(batcher.deadline(), Some(at(zero, 2000)));
        assert!(batcher.take_due(at(zero, 1999)).is_none());
        let batch = batcher.take_due(at(zero, 2000)).expect("the cap");
        assert_eq!(batch.css.len(), 1, "one file is in a batch once");
        // A change after the cap starts a new batch.
        batcher.add(file("style.css", ChangeKind::Css), at(zero, 2050));
        assert_eq!(batcher.deadline(), Some(at(zero, 2250)));
    }

    #[test]
    fn a_batch_with_a_reload_file_reloads_once_and_swaps_nothing() {
        let zero = Instant::now();
        let mut batcher = Batcher::new();
        for name in ["a.css", "b.css", "c.css", "d.css", "e.css"] {
            batcher.add(file(name, ChangeKind::Css), zero);
        }
        batcher.add(file("header.php", ChangeKind::Reload), at(zero, 10));
        batcher.add(file("Header.PHP", ChangeKind::Reload), at(zero, 20));
        let batch = batcher.take_due(at(zero, 220)).unwrap();
        assert_eq!(batch.reload.len(), 1, "another case is the same file");
        let outcome = settle(&wordpress(), &batch, &mut guard(), at(zero, 220));
        assert_eq!(outcome.change, Some((Vec::new(), true)));
    }

    #[test]
    fn stylesheets_swap_by_their_url_paths() {
        let zero = Instant::now();
        let mut batcher = Batcher::new();
        batcher.add(file("style.css", ChangeKind::Css), zero);
        batcher.add(file("other.css", ChangeKind::Css), zero);
        let batch = batcher.take_due(at(zero, 200)).unwrap();
        let outcome = settle(&wordpress(), &batch, &mut guard(), at(zero, 200));
        let expected = vec![
            "/wp-content/themes/x/style.css".to_owned(),
            "/wp-content/themes/x/other.css".to_owned(),
        ];
        assert_eq!(outcome.change, Some((expected, false)));
    }

    #[test]
    fn a_stylesheet_outside_the_web_root_fetches_every_stylesheet() {
        let laravel = WatchedProject {
            name: "shop".to_owned(),
            folder: PathBuf::from("D:\\www\\shop"),
            web_root: PathBuf::from("D:\\www\\shop\\public"),
        };
        let zero = Instant::now();
        let mut batcher = Batcher::new();
        for path in [
            "D:\\www\\shop\\public\\css\\app.css",
            "D:\\www\\shop\\resources\\css\\app.css",
        ] {
            let change = Change::File {
                path: PathBuf::from(path),
                kind: ChangeKind::Css,
            };
            batcher.add(change, zero);
        }
        let batch = batcher.take_due(at(zero, 200)).unwrap();
        let outcome = settle(&laravel, &batch, &mut guard(), at(zero, 200));
        assert_eq!(outcome.change, Some((Vec::new(), false)));
    }

    #[test]
    fn a_full_buffer_is_one_reload() {
        let zero = Instant::now();
        let mut batcher = Batcher::new();
        batcher.add(Change::FullBuffer, zero);
        batcher.add(file("style.css", ChangeKind::Css), at(zero, 50));
        let batch = batcher.take_due(at(zero, 250)).unwrap();
        assert!(batch.full_buffer);
        let outcome = settle(&wordpress(), &batch, &mut guard(), at(zero, 250));
        assert_eq!(outcome.change, Some((Vec::new(), true)));
    }

    #[test]
    fn an_empty_batch_sends_nothing() {
        let batch = Batch::new(Instant::now());
        let outcome = settle(&wordpress(), &batch, &mut guard(), Instant::now());
        assert_eq!(outcome.change, None);
    }

    /// Sends reload batches of one file, each starting some time after the batch before was
    /// sent, and returns the outcome of each.
    ///
    /// * `guard` - the loop guard.
    /// * `file` - the file in every batch.
    /// * `gaps` - for each batch, the milliseconds between the reload before and its first
    ///   change.
    fn reloads(guard: &mut LoopGuard, file: &Path, gaps: &[u64]) -> Vec<Outcome> {
        let project = wordpress();
        let mut now = Instant::now();
        let mut outcomes = Vec::new();
        for gap in gaps {
            let first = at(now, *gap);
            let mut batch = Batch::new(first);
            batch.add(Change::File {
                path: file.to_path_buf(),
                kind: ChangeKind::Reload,
            });
            now = first + QUIET;
            outcomes.push(settle(&project, &batch, guard, now));
        }
        outcomes
    }

    #[test]
    fn a_file_in_five_quick_reloads_in_a_row_is_left_out() {
        let config = PathBuf::from("D:\\www\\blog-wp\\wp-content\\wflogs\\config.php");
        let ignored = Arc::new(Mutex::new(HashSet::new()));
        let mut guard = LoopGuard::new(Arc::clone(&ignored));
        let outcomes = reloads(&mut guard, &config, &[0, 500, 500, 500, 500, 500]);
        for outcome in &outcomes[..4] {
            assert_eq!(outcome.change, Some((Vec::new(), true)));
            assert!(outcome.left_out.is_empty());
        }
        // The fifth reload is sent, and the file is left out from then on.
        assert_eq!(outcomes[4].change, Some((Vec::new(), true)));
        assert_eq!(outcomes[4].left_out, vec![config.clone()]);
        assert_eq!(outcomes[5].change, None, "the sixth change reloads nothing");
        assert!(guard.is_ignored(&config));
        assert_eq!(crate::sync::lock(&ignored).len(), 1, "kept for the run");
        // Another file still reloads.
        let other = PathBuf::from("D:\\www\\blog-wp\\index.php");
        let outcome = reloads(&mut guard, &other, &[0]).remove(0);
        assert_eq!(outcome.change, Some((Vec::new(), true)));
    }

    #[test]
    fn slow_or_broken_streaks_leave_nothing_out() {
        let config = PathBuf::from("D:\\www\\blog-wp\\wp-content\\wflogs\\config.php");
        // A gap of 2 s or more starts the count again.
        let mut slow = guard();
        let outcomes = reloads(&mut slow, &config, &[0, 500, 500, 500, 2000, 500, 500, 500]);
        assert!(outcomes.iter().all(|outcome| outcome.left_out.is_empty()));
        assert!(outcomes.iter().all(|outcome| outcome.change.is_some()));

        // A reload batch without the file breaks the streak.
        let mut broken = guard();
        let other = PathBuf::from("D:\\www\\blog-wp\\index.php");
        let mut left_out = Vec::new();
        for round in 0..8 {
            let file = if round == 3 { &other } else { &config };
            for outcome in reloads(&mut broken, file, &[300]) {
                left_out.extend(outcome.left_out);
            }
        }
        assert!(left_out.is_empty(), "never five in a row: {left_out:?}");
    }
}
