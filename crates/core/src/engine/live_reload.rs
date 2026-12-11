//! Live reload in the engine (roadmap 43.3, design updates BX 3 and 10): each PHP project's run
//! id in the hub, the watch of its folder while it runs with the switch on and the Web proxy
//! and the wake listener run, and the live view of the snapshot.
//!
//! A PHP project gets a new run id each time it reaches Running and an empty one when it
//! leaves it (Stop, a crash, a restart), so an open page reloads once after a restart and
//! waits while the project is stopped. The watch ends on Stop, a crash, the switch turned
//! off, the proxy or the listener gone, and before the folder is moved or deleted: a project
//! whose code folder is being removed is not watched, as in [`Core::folders_to_watch`].

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::{Core, Event};
use crate::api::{LiveState, LiveView, NoticeLevel, ProjectStatus};
use crate::live::LiveHub;
use crate::live::changes::WatchedProject;
use crate::live::watch::{LiveWatch, WatchSetup};
use crate::project::Runtime;

/// What the engine knows about one PHP project for live reload, read on each look.
#[derive(Debug, Clone)]
pub(super) struct LiveFacts {
    /// The project, its folder and its web root.
    pub project: WatchedProject,
    /// The saved switch.
    pub switch_on: bool,
    /// The project is Running.
    pub running: bool,
    /// Its code folder is being moved or deleted.
    pub removing_code: bool,
}

/// One run of a project: the files the loop guard left out in it.
type RunIgnored = Arc<Mutex<HashSet<String>>>;

/// Live reload's part of the engine.
pub(super) struct LiveReload {
    /// The hub the wake listener's streams read.
    pub hub: Arc<LiveHub>,
    /// Where the watches' notices go.
    events: Sender<Event>,
    /// The PHP projects whose run began, by name, with the files left out in the run.
    runs: HashMap<String, RunIgnored>,
    /// The running watches, by project name.
    watches: HashMap<String, LiveWatch>,
    /// Projects whose watch Windows refused; tried again once they stop being wanted.
    refused: HashSet<String>,
    /// The stylesheets whose stale `.min.css` was reported in this session.
    warned_min: Arc<Mutex<HashSet<String>>>,
}

impl LiveReload {
    /// Returns live reload with no run and no watch.
    ///
    /// * `hub` - the hub the wake listener's streams read.
    /// * `events` - the engine's channel, for the watches' notices.
    pub fn new(hub: Arc<LiveHub>, events: Sender<Event>) -> LiveReload {
        LiveReload {
            hub,
            events,
            runs: HashMap::new(),
            watches: HashMap::new(),
            refused: HashSet::new(),
            warned_min: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Brings the runs and the watches in line with the projects.
    ///
    /// * `projects` - every PHP project.
    /// * `serving` - the Web proxy and the wake listener run.
    ///
    /// Returns whether a run or a watch began or ended.
    pub fn apply(&mut self, projects: &[LiveFacts], serving: bool) -> bool {
        let mut changed = false;
        let names: Vec<&str> = projects
            .iter()
            .map(|facts| facts.project.name.as_str())
            .collect();
        // Projects deleted or no longer on PHP.
        let gone_runs: Vec<String> = self
            .runs
            .keys()
            .filter(|name| !names.contains(&name.as_str()))
            .cloned()
            .collect();
        for name in gone_runs {
            self.end_run(&name);
            changed = true;
        }
        let before = self.watches.len();
        self.watches
            .retain(|name, _| names.contains(&name.as_str()));
        changed |= self.watches.len() != before;
        self.refused.retain(|name| names.contains(&name.as_str()));

        for facts in projects {
            changed |= self.apply_run(facts);
            changed |= self.apply_watch(facts, serving);
        }
        changed
    }

    /// Begins or ends a project's run as it reaches or leaves Running.
    ///
    /// * `facts` - the project.
    ///
    /// Returns whether the run began or ended.
    fn apply_run(&mut self, facts: &LiveFacts) -> bool {
        let name = &facts.project.name;
        let began = self.runs.contains_key(name);
        if facts.running && !began {
            self.hub.begin_run(name);
            self.runs
                .insert(name.clone(), Arc::new(Mutex::new(HashSet::new())));
            return true;
        }
        if !facts.running && began {
            self.end_run(name);
            return true;
        }
        false
    }

    /// Ends a project's run: its pages wait, and the files left out in it count again.
    ///
    /// * `name` - the project.
    fn end_run(&mut self, name: &str) {
        self.hub.end_run(name);
        self.runs.remove(name);
    }

    /// Starts or ends a project's watch.
    ///
    /// * `facts` - the project.
    /// * `serving` - the Web proxy and the wake listener run.
    ///
    /// Returns whether the watch began or ended.
    fn apply_watch(&mut self, facts: &LiveFacts, serving: bool) -> bool {
        let name = &facts.project.name;
        let wanted = facts.switch_on && facts.running && serving && !facts.removing_code;
        if !wanted {
            self.refused.remove(name);
            return self.watches.remove(name).is_some();
        }
        let same = self
            .watches
            .get(name)
            .is_some_and(|watch| *watch.project() == facts.project);
        if same || self.refused.contains(name) {
            return false;
        }
        // A changed folder or web root: the old watch ends first.
        let ended = self.watches.remove(name).is_some();
        let Some(ignored) = self.runs.get(name).cloned() else {
            return ended;
        };
        let events = self.events.clone();
        let batch_events = self.events.clone();
        let batch_project = name.clone();
        let setup = WatchSetup {
            hub: Arc::clone(&self.hub),
            ignored,
            warned_min: Arc::clone(&self.warned_min),
            notices: Box::new(move |level, text| {
                let _ = events.send(Event::Notice { level, text });
            }),
            after_batch: Box::new(move || {
                let _ = batch_events.send(Event::LiveBatch(batch_project.clone()));
            }),
        };
        match LiveWatch::start(facts.project.clone(), setup) {
            Ok(watch) => {
                self.watches.insert(name.clone(), watch);
            }
            Err(error) => {
                tracing::warn!("cannot watch the folder of {name} for live reload: {error}");
                let _ = self.events.send(Event::Notice {
                    level: NoticeLevel::Warning,
                    text: format!("{name}: live reload cannot watch its folder: {error}"),
                });
                self.refused.insert(name.clone());
            }
        }
        true
    }

    /// Returns whether a project's folder is watched now.
    ///
    /// * `name` - the project.
    pub fn is_watching(&self, name: &str) -> bool {
        self.watches.contains_key(name)
    }

    /// Returns a text that changes when the number of connected pages changes, so the
    /// snapshot follows soon.
    pub fn signature(&self) -> String {
        let mut text = String::new();
        let mut names: Vec<&String> = self.watches.keys().collect();
        names.sort();
        for name in names {
            text.push_str(&format!("{name}:{};", self.hub.connected(name)));
        }
        text
    }
}

/// Returns where live reload of a PHP project stands (BX 4 and 11).
///
/// * `switch_on` - the saved switch.
/// * `running` - the project is Running.
/// * `serving` - the Web proxy and the wake listener run.
/// * `watching` - its folder is watched.
pub(super) fn live_state(
    switch_on: bool,
    running: bool,
    serving: bool,
    watching: bool,
) -> LiveState {
    if !switch_on {
        LiveState::Off
    } else if !running {
        LiveState::Waiting
    } else if !serving {
        LiveState::NoProxy
    } else if watching {
        LiveState::Watching
    } else {
        // Windows refused the watch, or it starts on the next look.
        LiveState::Waiting
    }
}

impl Core {
    /// Returns whether the Web proxy and the wake listener run, so pages can get live reload.
    fn live_serving(&self) -> bool {
        self.proxy.is_up() && self.wake_port.is_some()
    }

    /// Brings each PHP project's run id and folder watch in line with its state; runs on
    /// each tick and whenever the folder watch is synced (before a code folder is moved or
    /// deleted).
    pub(super) fn sync_live_reload(&mut self) {
        let mut facts = Vec::new();
        for entry in &self.projects {
            if !matches!(entry.project.runtime, Runtime::Php(_)) {
                continue;
            }
            facts.push(LiveFacts {
                project: WatchedProject {
                    name: entry.project.name.to_string(),
                    folder: entry.project.folder.clone(),
                    web_root: entry.project.web_root_path(),
                },
                switch_on: entry.project.behaviour.live_reload,
                running: entry.current_status() == ProjectStatus::Running,
                removing_code: entry.is_removing_code(),
            });
        }
        let serving = self.live_serving();
        if self.live.apply(&facts, serving) {
            self.dirty = true;
        }
    }

    /// Returns the live view of a project for the snapshot; `None` for Node.js and Bun.
    ///
    /// * `index` - the project's place in the list.
    /// * `status` - its status as the view shows it.
    pub(super) fn live_view(&self, index: usize, status: ProjectStatus) -> Option<LiveView> {
        let project = &self.projects[index].project;
        if !matches!(project.runtime, Runtime::Php(_)) {
            return None;
        }
        let name = project.name.as_str();
        let state = live_state(
            project.behaviour.live_reload,
            status == ProjectStatus::Running,
            self.live_serving(),
            self.live.is_watching(name),
        );
        Some(LiveView {
            state,
            connected: self.live.hub.connected(name),
            hints: self.projects[index].live_hints(),
            watch_script: self.projects[index].watch_script_offer(),
        })
    }

    /// Reads a project's folder hints again after a batch of changed files (design updates BX 6:
    /// a plugin may have been installed or the page cache filled).
    ///
    /// * `name` - the project whose files changed.
    pub(super) fn on_live_batch(&mut self, name: &str) {
        let Some(index) = self
            .projects
            .iter()
            .position(|entry| entry.project.name.as_str() == name)
        else {
            return;
        };
        if self.projects[index].refresh_live_hints() {
            self.dirty = true;
        }
    }

    /// Tells a project's open pages that its switch was turned off, so they stop listening,
    /// and ends the watch at once.
    ///
    /// * `name` - the project.
    pub(super) fn live_switched_off(&mut self, name: &str) {
        self.live.hub.publish_off(name);
        self.sync_live_reload();
    }
}
