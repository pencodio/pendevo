//! The time each part of the engine's start takes (roadmap milestone 26). Written to the log
//! as one line, so a slow start shows which part was slow. The stage names are the ones the
//! Loading state shows (design updates W).

use std::time::Duration;

/// One part of the engine's start, in the order the parts run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// The data folders, the settings and the catalog.
    Settings,
    /// The project files, their folders and the watch on them.
    Projects,
    /// The database instances.
    Databases,
    /// The HTTPS certificate authority and whether Windows trusts it.
    Https,
    /// HeidiSQL, the default terminal shell and the log watchers.
    Tools,
    /// Services left running by the last session.
    Leftovers,
    /// Unfinished installs removed and the build folders in `bin` read.
    BinScan,
    /// Version pins rewritten to build ids.
    Repin,
    /// The Components list and the Visual C++ runtimes.
    Components,
    /// The PATH slots checked.
    PathSlots,
    /// The first snapshot built.
    Snapshot,
}

impl Stage {
    /// Every stage, in the order the log line lists them.
    pub(super) const ALL: [Stage; 11] = [
        Stage::Settings,
        Stage::Projects,
        Stage::Databases,
        Stage::Https,
        Stage::Tools,
        Stage::Leftovers,
        Stage::BinScan,
        Stage::Repin,
        Stage::Components,
        Stage::PathSlots,
        Stage::Snapshot,
    ];

    /// Returns the stage's name in the log line.
    pub(super) fn name(self) -> &'static str {
        match self {
            Stage::Settings => "settings",
            Stage::Projects => "projects",
            Stage::Databases => "databases",
            Stage::Https => "https",
            Stage::Tools => "tools",
            Stage::Leftovers => "leftovers",
            Stage::BinScan => "bin scan",
            Stage::Repin => "repin",
            Stage::Components => "components",
            Stage::PathSlots => "path slots",
            Stage::Snapshot => "snapshot",
        }
    }

    /// Returns the stage's place in [`Stage::ALL`].
    fn index(self) -> usize {
        Stage::ALL
            .iter()
            .position(|stage| *stage == self)
            .unwrap_or_default()
    }
}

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
}
