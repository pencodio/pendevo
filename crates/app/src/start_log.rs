//! The window side of the start's times (roadmap milestone 26): from `main` to the window and
//! its first frame, written to the log as one line next to the engine's "start:" line. The
//! engine loads on its own thread meanwhile, so the window's first frame usually comes first.

use std::time::{Duration, Instant};

/// The time from the start of `main` to each step of opening the window.
pub struct StartLog {
    started: Instant,
    /// Each step's name and the time since `main` started when it ended.
    marks: Vec<(&'static str, Duration)>,
}

impl StartLog {
    /// Starts counting. Call first thing in `main`.
    pub fn new() -> StartLog {
        StartLog {
            started: Instant::now(),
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
        line(&self.marks)
    }
}

/// Returns the log line, for example "window: before engine 5 ms, engine thread 1 ms, tray 12 ms,
/// window 160 ms, first frame 80 ms; first frame 258 ms after start".
///
/// * `marks` - each step and the time since `main` started when it ended, in order.
fn line(marks: &[(&'static str, Duration)]) -> String {
    let mut parts: Vec<String> = Vec::new();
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
            line(&marks),
            "window: before engine 5 ms, engine thread 1 ms, tray 12 ms, window 160 ms, \
             first frame 80 ms; first frame 258 ms after start"
        );
    }
}
