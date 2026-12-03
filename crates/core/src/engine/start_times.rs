//! The time each part of the engine's start takes (roadmap milestone 26), and the stage the
//! window's Loading state shows meanwhile (design updates W). The times are written to the log
//! as one line, so a slow start shows which part was slow; the stage names are the same.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::api::{LoadGate, Snapshot, StartProgress};

use super::Repaint;

pub(super) use crate::api::StartStage as Stage;

/// The time spent in each stage, and the counts the log line shows with them.
#[derive(Debug, Clone, Default)]
pub(super) struct StartTimes {
    spent: [Duration; Stage::ALL.len()],
    /// The number of projects read.
    pub(super) projects: usize,
    /// The build folders found in `bin`.
    pub(super) folders: usize,
    /// The folders without a manifest that were run to recognise them.
    pub(super) detected: usize,
}

impl StartTimes {
    /// Adds time to a stage. A stage may run in more than one piece.
    ///
    /// * `stage` - the stage.
    /// * `time` - the time spent.
    pub(super) fn add(&mut self, stage: Stage, time: Duration) {
        self.spent[stage.index()] += time;
    }

    /// Returns the log line, for example "start: settings 3 ms, projects 12 ms (12), ...,
    /// snapshot 5 ms, other 1 ms; engine 1302 ms".
    ///
    /// * `total` - the time the whole engine start took; what no stage counted is shown as
    ///   "other".
    pub(super) fn line(&self, total: Duration) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut counted = Duration::ZERO;
        for stage in Stage::ALL {
            let spent = self.spent[stage.index()];
            counted += spent;
            let mut part = format!("{} {} ms", stage.name(), spent.as_millis());
            match stage {
                Stage::Projects => part.push_str(&format!(" ({})", self.projects)),
                Stage::BinScan => part.push_str(&format!(
                    " (folders {}, detected {})",
                    self.folders, self.detected
                )),
                _ => {}
            }
            parts.push(part);
        }
        let other = total.saturating_sub(counted);
        parts.push(format!("other {} ms", other.as_millis()));
        format!(
            "start: {}; engine {} ms",
            parts.join(", "),
            total.as_millis()
        )
    }
}

/// Tells the window which stage of the start runs now, before the first full snapshot, and
/// whether the window closed meanwhile.
pub(super) struct StartReporter {
    /// Where the progress is published, and the repaint after it; `None` reports nothing
    /// (a Rescan, or a test).
    target: Option<(Arc<RwLock<Arc<Snapshot>>>, Repaint)>,
    gate: Option<Arc<LoadGate>>,
    progress: StartProgress,
}

impl StartReporter {
    /// Creates a reporter that publishes each change as a loading snapshot.
    ///
    /// * `slot` - the snapshot slot the window reads.
    /// * `repaint` - asks the window to draw again.
    /// * `gate` - tells whether the window closed during the load.
    pub(super) fn new(
        slot: Arc<RwLock<Arc<Snapshot>>>,
        repaint: Repaint,
        gate: Arc<LoadGate>,
    ) -> StartReporter {
        StartReporter {
            target: Some((slot, repaint)),
            gate: Some(gate),
            progress: StartProgress::default(),
        }
    }

    /// Returns a reporter that reports nothing and is never cancelled.
    pub(super) fn quiet() -> StartReporter {
        StartReporter {
            target: None,
            gate: None,
            progress: StartProgress::default(),
        }
    }

    /// Notes that a stage begins.
    ///
    /// * `stage` - the stage.
    pub(super) fn stage(&mut self, stage: Stage) {
        self.progress.stage = stage;
        self.progress.furthest = self.progress.furthest.max(stage);
        if stage != Stage::BinScan {
            self.progress.folders = None;
        }
        self.publish();
    }

    /// Notes how many projects were found.
    ///
    /// * `count` - the number of projects.
    pub(super) fn projects(&mut self, count: usize) {
        self.progress.projects = Some(count);
        self.publish();
    }

    /// Notes how many database instances were found.
    ///
    /// * `count` - the number of instances.
    pub(super) fn databases(&mut self, count: usize) {
        self.progress.databases = Some(count);
        self.publish();
    }

    /// Notes the bin scan's progress, before each build folder.
    ///
    /// * `done` - the folders done.
    /// * `total` - all build folders.
    ///
    /// Returns `false` when the window closed and the scan should stop.
    pub(super) fn folder(&mut self, done: usize, total: usize) -> bool {
        if self.cancelled() {
            return false;
        }
        self.progress.folders = Some((done, total));
        self.publish();
        true
    }

    /// Returns whether the window closed during the load.
    pub(super) fn cancelled(&self) -> bool {
        self.gate.as_ref().is_some_and(|gate| gate.is_cancelled())
    }

    /// Returns the progress as reported so far.
    pub(super) fn progress(&self) -> &StartProgress {
        &self.progress
    }

    /// Publishes the progress as a loading snapshot and asks the window to draw again.
    fn publish(&self) {
        let Some((slot, repaint)) = &self.target else {
            return;
        };
        publish_loading(slot, repaint, self.progress.clone());
    }
}

/// Puts a loading snapshot in the slot and asks the window to draw again.
///
/// * `slot` - the snapshot slot the window reads.
/// * `repaint` - asks the window to draw again.
/// * `progress` - what the engine is loading.
pub(super) fn publish_loading(
    slot: &RwLock<Arc<Snapshot>>,
    repaint: &Repaint,
    progress: StartProgress,
) {
    let snapshot = Arc::new(Snapshot {
        loading: Some(progress),
        ..Snapshot::default()
    });
    match slot.write() {
        Ok(mut guard) => *guard = snapshot,
        Err(poisoned) => *poisoned.into_inner() = snapshot,
    }
    repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_lists_every_stage_in_order_with_its_counts() {
        let mut times = StartTimes::default();
        times.add(Stage::Settings, Duration::from_millis(3));
        times.add(Stage::Projects, Duration::from_millis(10));
        times.add(Stage::Projects, Duration::from_millis(2));
        times.add(Stage::BinScan, Duration::from_millis(996));
        times.add(Stage::Snapshot, Duration::from_millis(5));
        times.projects = 12;
        times.folders = 14;
        times.detected = 2;
        let line = times.line(Duration::from_millis(1020));
        assert_eq!(
            line,
            "start: settings 3 ms, projects 12 ms (12), databases 0 ms, https 0 ms, \
             tools 0 ms, leftovers 0 ms, bin scan 996 ms (folders 14, detected 2), repin 0 ms, \
             components 0 ms, path slots 0 ms, snapshot 5 ms, other 4 ms; engine 1020 ms"
        );
    }

    #[test]
    fn the_reporter_publishes_each_stage_and_the_bar_never_goes_back() {
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let repaint: Repaint = Arc::new(|| {});
        let gate = Arc::new(LoadGate::loading());
        let mut reporter = StartReporter::new(Arc::clone(&slot), repaint, Arc::clone(&gate));
        let loading = || slot.read().unwrap().loading.clone().unwrap();
        reporter.stage(Stage::Projects);
        reporter.projects(12);
        assert_eq!(loading().stage, Stage::Projects);
        assert_eq!(loading().projects, Some(12));
        reporter.stage(Stage::Tools);
        reporter.stage(Stage::Databases);
        assert_eq!(loading().stage, Stage::Databases);
        assert_eq!(loading().furthest, Stage::Tools);
        reporter.stage(Stage::BinScan);
        assert!(reporter.folder(5, 14));
        assert_eq!(loading().folders, Some((5, 14)));
        reporter.stage(Stage::Repin);
        assert_eq!(loading().folders, None);
    }

    #[test]
    fn the_bin_scan_stops_once_the_window_closed() {
        let slot = Arc::new(RwLock::new(Arc::new(Snapshot::default())));
        let repaint: Repaint = Arc::new(|| {});
        let gate = Arc::new(LoadGate::loading());
        let mut reporter = StartReporter::new(slot, repaint, Arc::clone(&gate));
        assert!(reporter.folder(0, 3));
        let handle = crate::api::CoreHandle::with_gate(
            std::sync::mpsc::channel().0,
            Arc::new(RwLock::new(Arc::new(Snapshot::default()))),
            Arc::clone(&gate),
        );
        assert!(handle.stop_loading());
        assert!(!reporter.folder(1, 3));
        assert!(!gate.finish_load());
        assert!(StartReporter::quiet().folder(1, 3));
    }
}
