//! The window side of the start's times (roadmap milestone 26): from `main` to the window and
//! its first frame, written to the log as one line next to the engine's "start:" line. The
//! engine loads on its own thread meanwhile, so the window's first frame usually comes first.

use std::time::{Duration, Instant};

/// The time from the start of `main` to each step of opening the window.
pub struct StartLog {
    started: Instant,
    /// The time from Windows creating the process to the start of `main`, when known.
    before_main: Option<Duration>,
    /// Each step's name and the time since `main` started when it ended.
    marks: Vec<(&'static str, Duration)>,
}

impl StartLog {
    /// Starts counting. Call first thing in `main`.
    pub fn new() -> StartLog {
        StartLog {
            started: Instant::now(),
            before_main: time_before_main(),
            marks: Vec::new(),
        }
    }

    /// Notes that a step has just ended.
    ///
    /// * `name` - the step, as the log line shows it.
    pub fn mark(&mut self, name: &'static str) {
        self.marks.push((name, self.started.elapsed()));
    }

    /// Notes the first frame and returns the log line.
    pub fn first_frame_line(mut self) -> String {
        self.mark("first frame");
        line(self.before_main, &self.marks)
    }
}

/// Returns how long the process ran before `main`, or `None` when Windows does not say.
fn time_before_main() -> Option<Duration> {
    #[cfg(windows)]
    {
        pendevo_core::platform::windows::time_since_this_process_started()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Returns the log line, for example "window: before main 40 ms, before engine 5 ms, engine
/// thread 1 ms, tray 12 ms, window 160 ms, first frame 80 ms; first frame 258 ms after start".
///
/// * `before_main` - the time from Windows creating the process to `main`; left out when `None`.
/// * `marks` - each step and the time since `main` started when it ended, in order.
fn line(before_main: Option<Duration>, marks: &[(&'static str, Duration)]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(before_main) = before_main {
        parts.push(format!("before main {} ms", before_main.as_millis()));
    }
    let mut previous = Duration::ZERO;
    for (name, at) in marks {
        let spent = at.saturating_sub(previous);
        parts.push(format!("{name} {} ms", spent.as_millis()));
        previous = *at;
    }
    format!(
        "window: {}; first frame {} ms after start",
        parts.join(", "),
        previous.as_millis()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_shows_its_own_time_and_the_total_comes_last() {
        let marks = [
            ("before engine", Duration::from_millis(5)),
            ("engine thread", Duration::from_millis(6)),
            ("tray", Duration::from_millis(18)),
            ("window", Duration::from_millis(178)),
            ("first frame", Duration::from_millis(258)),
        ];
        assert_eq!(
            line(None, &marks),
            "window: before engine 5 ms, engine thread 1 ms, tray 12 ms, window 160 ms, \
             first frame 80 ms; first frame 258 ms after start"
        );
    }

    #[test]
    fn the_time_before_main_comes_first_and_stays_out_of_the_total() {
        let marks = [
            ("before engine", Duration::from_millis(5)),
            ("first frame", Duration::from_millis(100)),
        ];
        assert_eq!(
            line(Some(Duration::from_millis(1234)), &marks),
            "window: before main 1234 ms, before engine 5 ms, first frame 95 ms; \
             first frame 100 ms after start"
        );
    }
}
