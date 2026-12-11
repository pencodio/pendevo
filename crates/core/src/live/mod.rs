//! The live reload hub (roadmap 43.2, design updates BX 8): what the engine tells the open
//! pages of a project, and the open event streams that pass it on.
//!
//! Each `GET /__pendevo/live` of the wake listener ([`crate::wake`]) opens a [`Subscription`]
//! for its project and writes every [`LiveEvent`] it gets to the page. The engine publishes:
//! [`LiveHub::begin_run`] and [`LiveHub::end_run`] when the project starts and stops (a
//! `hello` with the run id), [`LiveHub::publish_change`] for each batch of changed files, and
//! [`LiveHub::publish_off`] when the switch is turned off. At most [`MAX_STREAMS`] streams are
//! open at once, over all projects.
//!
//! The watch of a project folder ([`watch`]) gathers changed files into batches ([`batch`])
//! after sorting them by kind and folder ([`changes`]) and publishes them here (roadmap 43.3).

pub mod batch;
pub mod changes;
pub mod hints;
pub mod watch;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The most event streams open at once, over all projects (design updates BX 8).
pub const MAX_STREAMS: usize = 64;

/// The page script the Web proxy adds to the pages of a project with live reload on, served
/// at [`crate::wake::LIVE_SCRIPT_PATH`] (design updates BX 9).
pub const PAGE_SCRIPT: &str = include_str!("../../../../assets/templates/pendevo-live.js");

/// What the open pages of a project are told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveEvent {
    /// The project's current run: a new id after each start, empty while it does not run.
    Hello { run: String },
    /// One batch of changed files: the URL paths of the changed stylesheets, and whether the
    /// page reloads instead (then nothing is swapped).
    Change { css: Vec<String>, reload: bool },
    /// The switch was turned off: the page stops listening.
    Off,
}

impl LiveEvent {
    /// Returns the event as Server-Sent Events lines, ending with the empty line.
    pub fn to_sse(&self) -> String {
        match self {
            LiveEvent::Hello { run } => {
                format!(
                    "event: hello\ndata: {}\n\n",
                    serde_json::json!({ "run": run })
                )
            }
            LiveEvent::Change { css, reload } => format!(
                "event: change\ndata: {}\n\n",
                serde_json::json!({ "css": css, "reload": reload })
            ),
            LiveEvent::Off => "event: off\ndata: {}\n\n".to_owned(),
        }
    }
}

/// One project's state in the hub.
#[derive(Debug, Default)]
struct ProjectChannel {
    /// The current run id, empty while the project does not run.
    run: String,
    /// The open streams: their number and where their events go.
    streams: Vec<(u64, Sender<LiveEvent>)>,
}

/// The hub's state behind its lock.
#[derive(Debug, Default)]
struct HubState {
    /// Each project's channel, by project name.
    projects: HashMap<String, ProjectChannel>,
    /// The open streams over all projects.
    open: usize,
    /// The number the next stream gets.
    next_stream: u64,
    /// Set when the hub closed: no stream opens any more.
    closed: bool,
}

/// The live reload hub, shared by the engine and the wake listener.
#[derive(Debug)]
pub struct LiveHub {
    state: Mutex<HubState>,
    limit: usize,
}

impl Default for LiveHub {
    fn default() -> LiveHub {
        LiveHub::new()
    }
}

/// Counts run ids made in this PenDevo, so two made in the same millisecond differ.
static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

impl LiveHub {
    /// Returns an empty hub that allows [`MAX_STREAMS`] open streams.
    pub fn new() -> LiveHub {
        LiveHub::with_limit(MAX_STREAMS)
    }

    /// Returns an empty hub with another stream limit (tests).
    ///
    /// * `limit` - the most streams open at once.
    pub fn with_limit(limit: usize) -> LiveHub {
        LiveHub {
            state: Mutex::new(HubState::default()),
            limit,
        }
    }

    /// Locks the hub's state; a lock poisoned by a panic is taken over as it is.
    fn lock(&self) -> MutexGuard<'_, HubState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Opens a stream for a project's page.
    ///
    /// * `hub` - the hub; the subscription keeps it and leaves it when dropped.
    /// * `project` - the project's name.
    ///
    /// Returns the subscription, with the run id its `hello` starts with, or `None` when
    /// [`MAX_STREAMS`] streams are open already (or the hub closed).
    pub fn subscribe(hub: &Arc<LiveHub>, project: &str) -> Option<Subscription> {
        let mut state = hub.lock();
        if state.closed || state.open >= hub.limit {
            return None;
        }
        let (sender, receiver) = mpsc::channel();
        let id = state.next_stream;
        state.next_stream += 1;
        state.open += 1;
        let channel = state.projects.entry(project.to_owned()).or_default();
        channel.streams.push((id, sender));
        let run = channel.run.clone();
        Some(Subscription {
            hub: Arc::clone(hub),
            project: project.to_owned(),
            id,
            first_run: run,
            receiver,
        })
    }

    /// Starts a new run of a project: it gets a new run id, which no earlier run of any PenDevo
    /// had, and its open pages get a `hello` with it (a page that saw another id reloads).
    ///
    /// * `project` - the project's name.
    ///
    /// Returns the new run id.
    pub fn begin_run(&self, project: &str) -> String {
        let run = new_run_id();
        self.set_run(project, &run);
        run
    }

    /// Ends a project's run: its open pages get a `hello` with an empty id and wait.
    ///
    /// * `project` - the project's name.
    pub fn end_run(&self, project: &str) {
        self.set_run(project, "");
    }

    /// Sets a project's run id and tells its open pages, when it changed.
    ///
    /// * `project` - the project's name.
    /// * `run` - the run id, empty while the project does not run.
    fn set_run(&self, project: &str, run: &str) {
        let mut state = self.lock();
        let channel = state.projects.entry(project.to_owned()).or_default();
        if channel.run == run {
            return;
        }
        channel.run = run.to_owned();
        send_to_all(
            channel,
            &LiveEvent::Hello {
                run: run.to_owned(),
            },
        );
    }

    /// Returns a project's current run id, empty while it does not run.
    ///
    /// * `project` - the project's name.
    pub fn run_of(&self, project: &str) -> String {
        self.lock()
            .projects
            .get(project)
            .map(|channel| channel.run.clone())
            .unwrap_or_default()
    }

    /// Sends one batch of changed files to a project's open pages.
    ///
    /// * `project` - the project's name.
    /// * `css` - the URL paths of the changed stylesheets; empty when a changed `.css` has no
    ///   URL (the page then fetches every stylesheet again).
    /// * `reload` - whether the page reloads instead.
    pub fn publish_change(&self, project: &str, css: Vec<String>, reload: bool) {
        self.publish(project, &LiveEvent::Change { css, reload });
    }

    /// Tells a project's open pages that the switch was turned off; their streams end.
    ///
    /// * `project` - the project's name.
    pub fn publish_off(&self, project: &str) {
        self.publish(project, &LiveEvent::Off);
    }

    /// Sends an event to a project's open pages.
    ///
    /// * `project` - the project's name.
    /// * `event` - the event.
    fn publish(&self, project: &str, event: &LiveEvent) {
        let mut state = self.lock();
        if let Some(channel) = state.projects.get_mut(project) {
            send_to_all(channel, event);
        }
    }

    /// Returns how many pages of a project have a stream open.
    ///
    /// * `project` - the project's name.
    pub fn connected(&self, project: &str) -> usize {
        self.lock()
            .projects
            .get(project)
            .map(|channel| channel.streams.len())
            .unwrap_or_default()
    }

    /// Returns how many streams are open over all projects.
    pub fn open_streams(&self) -> usize {
        self.lock().open
    }

    /// Closes the hub when PenDevo closes: every open stream ends, and no new one opens.
    pub fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        for channel in state.projects.values_mut() {
            channel.streams.clear();
        }
    }

    /// Leaves the hub when a subscription is dropped.
    ///
    /// * `project` - the project's name.
    /// * `id` - the stream's number.
    fn leave(&self, project: &str, id: u64) {
        let mut state = self.lock();
        state.open = state.open.saturating_sub(1);
        if let Some(channel) = state.projects.get_mut(project) {
            channel.streams.retain(|(found, _)| *found != id);
        }
    }
}

/// Sends an event to each open stream of a project.
///
/// * `channel` - the project's channel.
/// * `event` - the event.
fn send_to_all(channel: &ProjectChannel, event: &LiveEvent) {
    for (_, sender) in &channel.streams {
        // A stream that ended meanwhile leaves the hub when its subscription is dropped.
        let _ = sender.send(event.clone());
    }
}

/// Returns a new run id: the time in milliseconds and a counter, so an id of a later PenDevo
/// never equals one an open page saw before.
fn new_run_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let count = RUN_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("{millis:x}-{count:x}")
}

/// One page's open stream: the events of its project, from the moment it opened.
#[derive(Debug)]
pub struct Subscription {
    hub: Arc<LiveHub>,
    project: String,
    id: u64,
    first_run: String,
    receiver: Receiver<LiveEvent>,
}

/// What a stream gets when it waits for its next event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// An event to write.
    Event(LiveEvent),
    /// Nothing came in the wait: the stream writes a comment, so the connection stays open.
    Quiet,
    /// The hub closed: the stream ends.
    Closed,
}

impl Subscription {
    /// Returns the project's run id when the stream opened, for its first `hello`.
    pub fn first_run(&self) -> &str {
        &self.first_run
    }

    /// Returns the project the stream is for.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// Waits for the next event.
    ///
    /// * `wait` - the longest wait.
    ///
    /// Returns the event, [`Next::Quiet`] when none came, or [`Next::Closed`].
    pub fn next(&self, wait: Duration) -> Next {
        match self.receiver.recv_timeout(wait) {
            Ok(event) => Next::Event(event),
            Err(RecvTimeoutError::Timeout) => Next::Quiet,
            Err(RecvTimeoutError::Disconnected) => Next::Closed,
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub.leave(&self.project, self.id);
    }
}

#[cfg(test)]
mod tests;
