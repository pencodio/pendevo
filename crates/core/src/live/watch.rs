//! The live reload watch of one project (roadmap 43.3, design updates BX 10): one recursive
//! `notify` watch on the project folder itself, never on a folder inside it (roadmap 39.7:
//! Windows refuses to rename or move a folder while a folder inside it is watched). It has a
//! watcher of its own, since `notify` keeps one watch per path per watcher and the folder watch
//! of milestone 39 holds the same folder without subfolders.
//!
//! Nothing is read at start: Windows reports changes as they come. A thread of its own
//! gathers them into batches, sends each batch to the project's open pages through the
//! [`LiveHub`], and reports the notices of BX 6 and 10. The watch ends when it is dropped.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use super::LiveHub;
use super::batch::{Batch, Batcher, Change, LoopGuard, path_key, settle};
use super::changes::WatchedProject;
use crate::api::NoticeLevel;

/// The stack of a watch's thread: it only sorts paths and sends small messages.
const THREAD_STACK: usize = 256 * 1024;

/// Where a watch's notices go: a level and the text.
pub type NoticeSink = Box<dyn Fn(NoticeLevel, String) + Send>;

/// What a watch needs besides its project.
pub struct WatchSetup {
    /// The hub the batches go to.
    pub hub: Arc<LiveHub>,
    /// The files the loop guard left out in this run of the project, by [`path_key`].
    pub ignored: Arc<Mutex<HashSet<String>>>,
    /// The stylesheets whose stale `.min.css` was reported in this PenDevo session, by
    /// [`path_key`]; shared by every watch.
    pub warned_min: Arc<Mutex<HashSet<String>>>,
    /// Where the notices go.
    pub notices: NoticeSink,
    /// Called after each batch was handled, so the engine can read the folder again (BX 6).
    pub after_batch: Box<dyn Fn() + Send>,
}

/// What the watch's thread gets.
enum Incoming {
    /// A report of the watcher.
    Event(notify::Event),
    /// The watch ends.
    Stop,
}

/// The live reload watch of one project; dropping it ends the watch.
pub struct LiveWatch {
    /// The project it watches.
    project: WatchedProject,
    /// The watcher; taken when the watch ends.
    watcher: Option<RecommendedWatcher>,
    /// Tells the thread to end.
    stop: Sender<Incoming>,
}

impl LiveWatch {
    /// Starts watching a project folder with its subfolders.
    ///
    /// * `project` - the project, its folder and its web root.
    /// * `setup` - the hub, the shared sets and where notices go.
    ///
    /// Returns the watch, or why Windows refused it (the folder is gone, for example).
    pub fn start(project: WatchedProject, setup: WatchSetup) -> Result<LiveWatch, String> {
        let (sender, receiver) = mpsc::channel();
        let reports = sender.clone();
        let handler = move |result: notify::Result<notify::Event>| {
            if let Ok(event) = result {
                let _ = reports.send(Incoming::Event(event));
            }
        };
        let mut watcher =
            notify::recommended_watcher(handler).map_err(|error| error.to_string())?;
        watcher
            .watch(&project.folder, RecursiveMode::Recursive)
            .map_err(|error| error.to_string())?;
        let thread_project = project.clone();
        std::thread::Builder::new()
            .name("pendevo-live-watch".to_owned())
            .stack_size(THREAD_STACK)
            .spawn(move || run(&thread_project, setup, &receiver))
            .map_err(|error| error.to_string())?;
        Ok(LiveWatch {
            project,
            watcher: Some(watcher),
            stop: sender,
        })
    }

    /// Returns the project the watch is for.
    pub fn project(&self) -> &WatchedProject {
        &self.project
    }
}

impl Drop for LiveWatch {
    fn drop(&mut self) {
        if let Some(mut watcher) = self.watcher.take() {
            // Waits until Windows let go of the folder, so a move or delete that follows is
            // not refused.
            let _ = watcher.unwatch(&self.project.folder);
        }
        let _ = self.stop.send(Incoming::Stop);
    }
}

/// The watch's thread: gathers changes and sends each due batch, until the watch ends.
///
/// * `project` - the watched project.
/// * `setup` - the hub, the shared sets and where notices go.
/// * `receiver` - the watcher's reports and the stop.
fn run(project: &WatchedProject, setup: WatchSetup, receiver: &Receiver<Incoming>) {
    let mut batcher = Batcher::new();
    let mut guard = LoopGuard::new(Arc::clone(&setup.ignored));
    loop {
        let incoming = match batcher.deadline() {
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                match receiver.recv_timeout(wait) {
                    Ok(incoming) => Some(incoming),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            None => match receiver.recv() {
                Ok(incoming) => Some(incoming),
                Err(_) => return,
            },
        };
        match incoming {
            Some(Incoming::Stop) => return,
            Some(Incoming::Event(event)) => {
                let now = Instant::now();
                for change in changes_of(project, &event) {
                    batcher.add(change, now);
                }
            }
            None => {}
        }
        if let Some(batch) = batcher.take_due(Instant::now()) {
            send_batch(project, &setup, &mut guard, &batch);
        }
    }
}

/// Sends a due batch to the pages and reports its notices.
///
/// * `project` - the watched project.
/// * `setup` - the hub, the shared sets and where notices go.
/// * `guard` - the project's loop guard.
/// * `batch` - the batch.
fn send_batch(project: &WatchedProject, setup: &WatchSetup, guard: &mut LoopGuard, batch: &Batch) {
    let outcome = settle(project, batch, guard, Instant::now());
    if let Some((css, reload)) = outcome.change {
        setup.hub.publish_change(&project.name, css, reload);
    }
    for file in &outcome.left_out {
        (setup.notices)(NoticeLevel::Warning, loop_notice(project, file));
    }
    for css in &batch.css {
        let Some(min) = stale_min_css(css) else {
            continue;
        };
        let first_time = crate::sync::lock(&setup.warned_min).insert(path_key(css));
        if first_time {
            (setup.notices)(NoticeLevel::Warning, stale_min_notice(project, css, &min));
        }
    }
    (setup.after_batch)();
}

/// Returns the changes a report of the watcher holds: each path that counts, or a full
/// buffer. Reads and other reports without a path change count for nothing.
///
/// * `project` - the watched project.
/// * `event` - the report.
pub fn changes_of(project: &WatchedProject, event: &notify::Event) -> Vec<Change> {
    if event.need_rescan() {
        return vec![Change::FullBuffer];
    }
    let counts = matches!(
        event.kind,
        notify::EventKind::Any
            | notify::EventKind::Create(_)
            | notify::EventKind::Modify(_)
            | notify::EventKind::Remove(_)
    );
    if !counts {
        return Vec::new();
    }
    let mut changes = Vec::new();
    for path in &event.paths {
        if let Some(kind) = project.classify(path) {
            changes.push(Change::File {
                path: path.clone(),
                kind,
            });
        }
    }
    changes
}

/// Returns the `X.min.css` next to a changed `X.css` when it is older, so a page that loads
/// it shows no change (BX 6). Reads the times of the two files only.
///
/// * `css` - the changed stylesheet.
///
/// Returns the older `.min.css`, or `None`.
pub fn stale_min_css(css: &Path) -> Option<PathBuf> {
    let name = css.file_name()?.to_string_lossy().into_owned();
    let lower = name.to_lowercase();
    if !lower.ends_with(".css") || lower.ends_with(".min.css") {
        return None;
    }
    let stem = name.get(..name.len() - ".css".len())?;
    let min = css.with_file_name(format!("{stem}.min.css"));
    let changed_at = std::fs::metadata(css).ok()?.modified().ok()?;
    let min_at = std::fs::metadata(&min).ok()?.modified().ok()?;
    if min_at < changed_at { Some(min) } else { None }
}

/// Returns the notice of a stale `.min.css` (BX 6): "blog-wp: style.css changed, but
/// style.min.css next to it is older. …".
///
/// * `project` - the watched project.
/// * `css` - the changed stylesheet.
/// * `min` - the older `.min.css` next to it.
pub fn stale_min_notice(project: &WatchedProject, css: &Path, min: &Path) -> String {
    let css_name = file_name(css);
    let min_name = file_name(min);
    format!(
        "{}: {css_name} changed, but {min_name} next to it is older. A page that loads \
         {min_name} shows no change: turn on debug, or build {min_name} too.",
        project.name
    )
}

/// Returns the notice of a file the loop guard left out (BX 10): "Live reload now ignores
/// wp-content/wflogs/config.php in blog-wp: it changes each time the page loads."
///
/// * `project` - the watched project.
/// * `file` - the file left out.
pub fn loop_notice(project: &WatchedProject, file: &Path) -> String {
    format!(
        "Live reload now ignores {} in {}: it changes each time the page loads.",
        project.shown_path(file),
        project.name
    )
}

/// Returns a file's name, or the whole path when it has none.
///
/// * `path` - the file.
fn file_name(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::live::{LiveEvent, Next};

    /// Makes an empty test folder with a WordPress theme folder in it.
    ///
    /// * `case` - names the folder.
    ///
    /// Returns the test folder and the project in it (`site`).
    fn site(case: &str) -> (PathBuf, WatchedProject) {
        let root = std::env::temp_dir().join(format!("pendevo-live-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("site");
        std::fs::create_dir_all(folder.join("wp-content\\themes\\x")).unwrap();
        std::fs::create_dir_all(folder.join("node_modules\\pkg")).unwrap();
        let project = WatchedProject {
            name: "blog".to_owned(),
            folder: folder.clone(),
            web_root: folder,
        };
        (root, project)
    }

    /// Returns a watch setup on a hub, with the notices going to a channel.
    ///
    /// * `hub` - the hub.
    ///
    /// Returns the setup and the notices' receiver.
    fn setup(hub: &Arc<LiveHub>) -> (WatchSetup, Receiver<(NoticeLevel, String)>) {
        let (sender, notices) = mpsc::channel();
        let sender = Mutex::new(sender);
        let setup = WatchSetup {
            hub: Arc::clone(hub),
            ignored: Arc::new(Mutex::new(HashSet::new())),
            warned_min: Arc::new(Mutex::new(HashSet::new())),
            notices: Box::new(move |level, text| {
                let _ = crate::sync::lock(&sender).send((level, text));
            }),
            after_batch: Box::new(|| {}),
        };
        (setup, notices)
    }

    /// Waits for the next change event of a stream, skipping nothing else.
    ///
    /// * `stream` - the stream.
    ///
    /// Returns the stylesheets and whether the page reloads.
    fn next_change(stream: &crate::live::Subscription) -> (Vec<String>, bool) {
        match stream.next(Duration::from_secs(10)) {
            Next::Event(LiveEvent::Change { css, reload }) => (css, reload),
            other => unreachable!("expected a change, got {other:?}"),
        }
    }

    #[test]
    fn the_watched_folder_can_be_renamed_while_watched() {
        let (root, project) = site("rename");
        let hub = Arc::new(LiveHub::new());
        let (setup, _notices) = setup(&hub);
        let watch = LiveWatch::start(project.clone(), setup).unwrap();

        // A folder inside, then the watched folder itself (roadmap 39.7).
        let themes = project.folder.join("wp-content\\themes");
        std::fs::rename(&themes, project.folder.join("wp-content\\themes-old")).unwrap();
        let moved = root.join("site-moved");
        std::fs::rename(&project.folder, &moved).expect("the watched folder can be renamed");
        std::fs::rename(&moved, &project.folder).unwrap();
        drop(watch);
        // Once the watch ended, the folder can be deleted too.
        std::fs::remove_dir_all(&root).expect("the folder is let go");
    }

    #[test]
    fn changes_reach_the_pages_in_batches() {
        let (root, project) = site("batches");
        let hub = Arc::new(LiveHub::new());
        let stream = LiveHub::subscribe(&hub, "blog").unwrap();
        let (setup, notices) = setup(&hub);
        let watch = LiveWatch::start(project.clone(), setup).unwrap();
        let theme = project.folder.join("wp-content\\themes\\x");

        std::fs::write(theme.join("style.css"), "a{}").unwrap();
        std::fs::write(theme.join("style.scss"), "a{}").unwrap();
        assert_eq!(
            next_change(&stream),
            (vec!["/wp-content/themes/x/style.css".to_owned()], false)
        );

        std::fs::write(theme.join("index.php"), "<?php").unwrap();
        std::fs::write(theme.join("other.css"), "b{}").unwrap();
        assert_eq!(next_change(&stream), (Vec::new(), true));

        // Other kinds and left-out folders send nothing.
        std::fs::write(theme.join("logo.png"), "png").unwrap();
        std::fs::write(project.folder.join("node_modules\\pkg\\index.js"), "x").unwrap();
        assert_eq!(stream.next(Duration::from_millis(800)), Next::Quiet);
        assert!(notices.try_recv().is_err(), "no notice");

        drop(watch);
        std::fs::write(theme.join("index.php"), "<?php echo 1;").unwrap();
        assert_eq!(
            stream.next(Duration::from_millis(800)),
            Next::Quiet,
            "the watch ended"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_older_min_css_gives_one_notice_per_file() {
        let (root, project) = site("min");
        let theme = project.folder.join("wp-content\\themes\\x");
        let min = theme.join("style.min.css");
        std::fs::write(&min, "a{}").unwrap();
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&min)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        let hub = Arc::new(LiveHub::new());
        let stream = LiveHub::subscribe(&hub, "blog").unwrap();
        let (setup, notices) = setup(&hub);
        let watch = LiveWatch::start(project, setup).unwrap();

        std::fs::write(theme.join("style.css"), "a{}").unwrap();
        next_change(&stream);
        let (level, text) = notices.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(level, NoticeLevel::Warning);
        assert_eq!(
            text,
            "blog: style.css changed, but style.min.css next to it is older. A page that loads \
             style.min.css shows no change: turn on debug, or build style.min.css too."
        );
        // Once per file and session.
        std::fs::write(theme.join("style.css"), "b{}").unwrap();
        next_change(&stream);
        assert!(notices.recv_timeout(Duration::from_millis(300)).is_err());

        drop(watch);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_newer_or_missing_min_css_is_not_stale() {
        let (root, project) = site("min-fresh");
        let theme = project.folder.join("wp-content\\themes\\x");
        let css = theme.join("style.css");
        std::fs::write(&css, "a{}").unwrap();
        assert_eq!(stale_min_css(&css), None, "no .min.css");
        let min = theme.join("style.min.css");
        std::fs::write(&min, "a{}").unwrap();
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&css)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        assert_eq!(stale_min_css(&css), None, "the .min.css is newer");
        assert_eq!(stale_min_css(&min), None, "a .min.css itself");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_loop_notice_names_the_file_from_the_project_folder() {
        let project = WatchedProject {
            name: "blog-wp".to_owned(),
            folder: PathBuf::from("D:\\www\\blog-wp"),
            web_root: PathBuf::from("D:\\www\\blog-wp"),
        };
        let file = Path::new("D:\\www\\blog-wp\\wp-content\\wflogs\\config.php");
        assert_eq!(
            loop_notice(&project, file),
            "Live reload now ignores wp-content/wflogs/config.php in blog-wp: it changes each \
             time the page loads."
        );
    }

    #[test]
    fn a_full_buffer_and_reads_are_told_apart() {
        let project = WatchedProject {
            name: "blog".to_owned(),
            folder: PathBuf::from("D:\\www\\blog"),
            web_root: PathBuf::from("D:\\www\\blog"),
        };
        let full =
            notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert_eq!(changes_of(&project, &full), vec![Change::FullBuffer]);
        let read = notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Any))
            .add_path(PathBuf::from("D:\\www\\blog\\index.php"));
        assert!(changes_of(&project, &read).is_empty());
        let renamed = notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Name(notify::event::RenameMode::Both),
        ))
        .add_path(PathBuf::from("D:\\www\\blog\\a.tmp"))
        .add_path(PathBuf::from("D:\\www\\blog\\style.css"));
        assert_eq!(
            changes_of(&project, &renamed),
            vec![Change::File {
                path: PathBuf::from("D:\\www\\blog\\style.css"),
                kind: super::super::changes::ChangeKind::Css,
            }]
        );
    }
}
