//! Live reload in the engine (roadmap 43.3, design updates BX 3 and 10): the run ids, the
//! watches and when they begin and end, and the live view of the snapshot.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use super::Event;
use super::links::engine_tests::{add_project, engine, finish, project_index};
use super::live_reload::{LiveFacts, LiveReload, live_state};
use crate::api::{LiveState, Save};
use crate::live::changes::WatchedProject;
use crate::live::{LiveEvent, LiveHub, Next};
use crate::project::{JsEngine, JsRuntime, Runtime};

/// Makes an empty project folder for a test.
///
/// * `case` - names the folder.
///
/// Returns the folder.
fn folder(case: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("pendevo-live-engine-{case}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The facts of the PHP project `blog` in a folder.
///
/// * `folder` - its folder.
/// * `running` - it is Running.
fn blog(folder: &std::path::Path, running: bool) -> LiveFacts {
    LiveFacts {
        project: WatchedProject {
            name: "blog".to_owned(),
            folder: folder.to_path_buf(),
            web_root: folder.to_path_buf(),
        },
        switch_on: true,
        running,
        removing_code: false,
    }
}

/// Returns live reload on a new hub, and the receiver of its notices.
fn live() -> (LiveReload, Arc<LiveHub>, Receiver<Event>) {
    let hub = Arc::new(LiveHub::new());
    let (events, received) = std::sync::mpsc::channel();
    (LiveReload::new(Arc::clone(&hub), events), hub, received)
}

#[test]
fn each_running_gets_a_new_run_id_and_stopping_empties_it() {
    let folder = folder("runs");
    let (mut live, hub, _events) = live();
    let stream = LiveHub::subscribe(&hub, "blog").unwrap();

    assert!(!live.apply(&[blog(&folder, false)], true), "nothing begins");
    assert_eq!(hub.run_of("blog"), "");

    assert!(live.apply(&[blog(&folder, true)], true));
    let first = hub.run_of("blog");
    assert!(!first.is_empty());
    assert!(live.is_watching("blog"));
    assert_eq!(
        stream.next(Duration::from_secs(1)),
        Next::Event(LiveEvent::Hello { run: first.clone() })
    );
    assert!(
        !live.apply(&[blog(&folder, true)], true),
        "still the same run"
    );

    // Stop or a crash: the pages wait and the watch ends.
    assert!(live.apply(&[blog(&folder, false)], true));
    assert_eq!(hub.run_of("blog"), "");
    assert!(!live.is_watching("blog"));
    assert_eq!(
        stream.next(Duration::from_secs(1)),
        Next::Event(LiveEvent::Hello { run: String::new() })
    );

    // Running again: another id, so an open page reloads once.
    live.apply(&[blog(&folder, true)], true);
    let second = hub.run_of("blog");
    assert!(!second.is_empty());
    assert_ne!(first, second);

    // A project that is gone (deleted, or no longer on PHP) ends its run and its watch.
    assert!(live.apply(&[], true));
    assert_eq!(hub.run_of("blog"), "");
    assert!(!live.is_watching("blog"));
    drop(live);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_watch_runs_only_with_the_switch_the_proxy_and_the_folder() {
    let folder = folder("watch");
    let (mut live, hub, _events) = live();

    // The proxy or the listener does not run: the run begins, the watch does not.
    live.apply(&[blog(&folder, true)], false);
    assert!(!hub.run_of("blog").is_empty());
    assert!(!live.is_watching("blog"));
    live.apply(&[blog(&folder, true)], true);
    assert!(live.is_watching("blog"));
    live.apply(&[blog(&folder, true)], false);
    assert!(!live.is_watching("blog"), "the proxy stopped");
    let run = hub.run_of("blog");
    assert!(!run.is_empty(), "the project still runs");

    // The switch turned off.
    live.apply(&[blog(&folder, true)], true);
    let mut off = blog(&folder, true);
    off.switch_on = false;
    assert!(live.apply(std::slice::from_ref(&off), true));
    assert!(!live.is_watching("blog"));
    assert_eq!(hub.run_of("blog"), run, "the run goes on");

    // The code folder is moved or deleted: the watch ends first, and the folder can go.
    live.apply(&[blog(&folder, true)], true);
    let mut removing = blog(&folder, true);
    removing.removing_code = true;
    live.apply(std::slice::from_ref(&removing), true);
    assert!(!live.is_watching("blog"));
    let moved = folder.with_file_name(format!(
        "{}-moved",
        folder.file_name().unwrap().to_string_lossy()
    ));
    std::fs::rename(&folder, &moved).expect("nothing holds the folder");
    let _ = std::fs::remove_dir_all(moved);
}

#[test]
fn a_folder_that_cannot_be_watched_is_reported_once() {
    let gone = folder("gone").join("missing");
    let (mut live, _hub, events) = live();
    live.apply(&[blog(&gone, true)], true);
    assert!(!live.is_watching("blog"));
    let notice = events.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(
        matches!(&notice, Event::Notice { text, .. } if text.starts_with("blog: live reload cannot watch its folder")),
        "{notice:?}"
    );
    live.apply(&[blog(&gone, true)], true);
    assert!(events.try_recv().is_err(), "not every tick");
    let _ = std::fs::remove_dir_all(gone.parent().unwrap());
}

#[test]
fn the_live_state_follows_the_switch_the_run_and_the_proxy() {
    assert_eq!(live_state(false, true, true, true), LiveState::Off);
    assert_eq!(live_state(true, false, true, false), LiveState::Waiting);
    assert_eq!(live_state(true, true, false, false), LiveState::NoProxy);
    assert_eq!(live_state(true, true, true, true), LiveState::Watching);
    assert_eq!(LiveState::NoProxy.word(), "no_proxy");
    assert_eq!(LiveState::Watching.word(), "watching");
    assert_eq!(LiveState::Waiting.word(), "waiting");
    assert_eq!(LiveState::Off.word(), "off");
}

#[test]
fn the_snapshot_has_a_live_view_for_php_projects_only() {
    let (mut core, _build) = engine("live-view-state");
    let shop = add_project(&mut core, "shop", &[], 18_310);
    let index = project_index(&core, &shop);
    core.projects[index].project.behaviour.live_reload = true;
    let api = add_project(&mut core, "api", &[], 18_320);
    let api_index = project_index(&core, &api);
    core.projects[api_index].project.runtime = Runtime::Js(JsRuntime {
        engine: JsEngine::Node,
        version: "22.11.0".to_owned(),
        app_port: crate::ports::Port(18_321),
    });
    core.sync_live_reload();

    let view = core.project_view(index).live.expect("a PHP project");
    assert_eq!(
        view.state,
        LiveState::Waiting,
        "starts when the project runs"
    );
    assert_eq!(view.connected, 0);
    assert!(!view.is_connected());
    assert!(core.project_view(api_index).live.is_none(), "Node.js");

    core.projects[index].project.behaviour.live_reload = false;
    let view = core.project_view(index).live.unwrap();
    assert_eq!(view.state, LiveState::Off);
    finish(core);
}

/// Saves a project and checks that it was saved.
///
/// * `core` - the engine.
/// * `project` - the edited project.
fn save(core: &mut super::Core, project: crate::project::Project) {
    let request = Save::new(project, None);
    let id = request.request;
    core.save_project(*request);
    let outcome = core
        .saves
        .iter()
        .find(|outcome| outcome.request == id)
        .expect("the save has an outcome");
    assert!(outcome.saved, "not saved: {}", outcome.message);
}

#[test]
fn saving_the_switch_off_tells_the_open_pages() {
    let (mut core, _build) = engine("live-switch-saved-off");
    let shop = add_project(&mut core, "shop", &[], 18_330);
    let index = project_index(&core, &shop);
    let mut on = core.projects[index].project.clone();
    on.behaviour.live_reload = true;
    save(&mut core, on);
    let hub = Arc::clone(&core.live.hub);
    let stream = LiveHub::subscribe(&hub, "shop").unwrap();

    let mut off = core.projects[index].project.clone();
    off.behaviour.live_reload = false;
    save(&mut core, off);
    assert_eq!(
        stream.next(Duration::from_secs(1)),
        Next::Event(LiveEvent::Off)
    );
    // Saving another change while it is off sends nothing more.
    let mut other = core.projects[index].project.clone();
    other.behaviour.start_on_open = !other.behaviour.start_on_open;
    save(&mut core, other);
    assert_eq!(stream.next(Duration::from_millis(100)), Next::Quiet);
    drop(stream);
    finish(core);
}
