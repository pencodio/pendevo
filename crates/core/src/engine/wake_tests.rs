//! Starting a project from the start page in the browser (roadmap 40.3, design updates BL):
//! the engine's side of Start from the browser, and what the start page shows, built from the
//! snapshot.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use super::Core;
use super::links::engine_tests::{
    add_instance, add_project, busy, engine, finish, instance_runs, project_index,
};
use crate::api::{Command, CoreHandle, ProjectStatus, Snapshot};
use crate::project::ProjectId;
use crate::wake::{PartState, WakeState, wake_status_at};

/// Publishes a snapshot and returns it.
///
/// * `core` - the engine.
fn snapshot(core: &mut Core) -> Arc<Snapshot> {
    core.publish();
    match core.slot.read() {
        Ok(guard) => Arc::clone(&guard),
        Err(poisoned) => Arc::clone(&poisoned.into_inner()),
    }
}

/// Returns when the snapshot says an instance's start began.
///
/// * `snapshot` - the snapshot.
/// * `name` - the instance.
fn instance_started(snapshot: &Snapshot, name: &str) -> Option<u64> {
    snapshot
        .instances
        .iter()
        .find(|view| view.instance.name == name)
        .and_then(|view| view.started_ms)
}

#[test]
fn a_second_project_waits_for_the_same_instance_start() {
    let (mut core, build) = engine("wake-shared");
    add_instance(&mut core, &build, "redis-a", 16_391);
    let shop = add_project(&mut core, "shop", &["redis-a"], 18_087);
    let blog = add_project(&mut core, "blog", &["redis-a"], 18_088);

    core.start_from_browser(&shop);
    assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));
    let first = snapshot(&mut core);
    let began = instance_started(&first, "redis-a").expect("no start time");

    // blog is opened in another tab while shop's start of redis-a runs.
    std::thread::sleep(Duration::from_millis(30));
    core.start_from_browser(&blog);
    let second = snapshot(&mut core);
    assert_eq!(
        instance_started(&second, "redis-a"),
        Some(began),
        "the instance was started a second time"
    );
    assert!(core.projects[project_index(&core, &blog)].is_waiting_for_links());

    // Both tabs show the same row with the same time: since the instance's start began.
    let now = began + 4_000;
    let shop_page = wake_status_at(&second, "shop", now).unwrap();
    let blog_page = wake_status_at(&second, "blog", now).unwrap();
    assert_eq!(shop_page.state, WakeState::Starting);
    assert_eq!(shop_page.parts[0], blog_page.parts[0]);
    assert_eq!(shop_page.parts[0].key, "instance:redis-a");
    assert_eq!(shop_page.parts[0].detail.as_deref(), Some("redis-a"));
    assert_eq!(shop_page.parts[0].state, PartState::Starting);
    assert_eq!(shop_page.parts[0].elapsed_ms, Some(4_000));
    for part in &shop_page.parts[1..] {
        assert_eq!(part.state, PartState::Waiting, "{part:?}");
    }
    assert_eq!(shop_page.parts.last().unwrap().key, "open");

    // Once it runs, both projects go on to their own parts.
    instance_runs(&mut core, "redis-a");
    core.advance_link_waits();
    assert!(!core.projects[project_index(&core, &shop)].is_waiting_for_links());
    assert!(!core.projects[project_index(&core, &blog)].is_waiting_for_links());
    finish(core);
}

#[test]
fn a_running_instance_is_not_started_again_from_the_browser() {
    let (mut core, build) = engine("wake-running");
    add_instance(&mut core, &build, "redis-a", 16_392);
    let shop = add_project(&mut core, "shop", &["redis-a"], 18_089);
    let index = core.instance_index("redis-a").unwrap();
    core.instances[index].running_for_test = true;
    core.start_from_browser(&shop);
    assert_eq!(
        busy(&core, "redis-a"),
        None,
        "the instance was started again"
    );
    finish(core);
}

#[test]
fn a_failed_instance_fails_the_page_with_the_parts_after_it_not_started() {
    let (mut core, build) = engine("wake-failed");
    add_instance(&mut core, &build, "redis-a", 16_393);
    let shop = add_project(&mut core, "shop", &["redis-a"], 18_090);
    core.start_from_browser(&shop);
    core.on_instance_done(
        "redis-a",
        Err("Port 16393 is in use by another program.".to_owned()),
        None,
    );
    core.advance_link_waits();
    let page = wake_status_at(&snapshot(&mut core), "shop", 0).unwrap();
    assert_eq!(page.state, WakeState::Failed);
    assert_eq!(page.parts[0].state, PartState::Failed);
    assert!(page.parts.len() > 2);
    for part in &page.parts[1..] {
        assert_eq!(part.state, PartState::NotStarted, "{part:?}");
    }
    assert!(!page.log.is_empty());
    assert!(
        page.log.iter().any(|line| line.contains("redis-a")),
        "{:?}",
        page.log
    );

    // Try again: the Crashed project starts again, as Restart does.
    core.start_from_browser(&shop);
    let view = core.project_view(project_index(&core, &shop));
    assert_eq!(view.status, ProjectStatus::Starting);
    assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));
    finish(core);
}

#[test]
fn a_stopped_project_shows_every_part_waiting() {
    let (mut core, _build) = engine("wake-stopped");
    let shop = add_project(&mut core, "shop", &[], 18_091);
    let page = wake_status_at(&snapshot(&mut core), "shop", 0).unwrap();
    assert_eq!(page.state, WakeState::Stopped);
    assert_eq!(page.domain, "shop.localhost");
    assert!(page.url.ends_with("shop.localhost"), "{}", page.url);
    let keys: Vec<&str> = page.parts.iter().map(|part| part.key.as_str()).collect();
    assert_eq!(keys, vec!["php-cgi", "nginx", "open"]);
    assert_eq!(page.parts[0].name.split(' ').next(), Some("PHP"));
    assert_eq!(page.parts[1].name, "Nginx");
    for part in &page.parts {
        assert_eq!(part.state, PartState::Waiting);
    }
    assert!(page.log.is_empty());
    assert!(wake_status_at(&snapshot(&mut core), "other", 0).is_none());
    let _ = shop;
    finish(core);
}

#[test]
fn the_listener_sends_start_from_browser_and_answers_the_status() {
    let (mut core, _build) = engine("wake-listener");
    add_project(&mut core, "shop", &[], 18_092);
    let published = snapshot(&mut core);
    let (sender, commands) = std::sync::mpsc::channel();
    let handle = CoreHandle::new(sender, Arc::new(RwLock::new(published)));
    let hub = Arc::new(crate::live::LiveHub::new());
    let key = Some("secret-key-123456");
    let request = |method: &str, path: &str| {
        crate::wake::Request::parse(
            format!(
                "{method} {path} HTTP/1.1\r\nX-PenDevo-Proxy: secret-key-123456\r\n\
                 X-PenDevo-Project: shop\r\nSec-Fetch-Site: same-origin\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let wait = Duration::from_millis(20);

    let status = crate::wake::answer(
        &request("GET", "/__pendevo/status"),
        key,
        &handle,
        &hub,
        wait,
    );
    assert_eq!(status.status(), 200);
    assert!(
        status.body().contains("\"state\":\"stopped\""),
        "{}",
        status.body()
    );
    assert!(commands.try_recv().is_err(), "status started the project");

    let start = crate::wake::answer(
        &request("POST", "/__pendevo/start"),
        key,
        &handle,
        &hub,
        wait,
    );
    assert_eq!(start.status(), 200, "{}", start.body());
    assert!(start.body().contains("\"parts\":["), "{}", start.body());
    let sent: Vec<Command> = commands.try_iter().collect();
    assert!(
        matches!(sent.as_slice(), [Command::StartFromBrowser(id)] if *id == ProjectId::new("shop").unwrap()),
        "{sent:?}"
    );
    finish(core);
}

#[test]
fn plain_http_without_fetch_metadata_needs_its_own_origin() {
    // Browsers send no Sec-Fetch headers to plain http on a suffix other than localhost
    // (design updates BL 13).
    let (mut core, _build) = engine("wake-plain-http");
    let shop = add_project(&mut core, "shop", &[], 18_093);
    let index = project_index(&core, &shop);
    core.projects[index].project.domain = "shop.test".to_owned();
    let published = snapshot(&mut core);
    let (sender, commands) = std::sync::mpsc::channel();
    let handle = CoreHandle::new(sender, Arc::new(RwLock::new(published)));
    let hub = Arc::new(crate::live::LiveHub::new());
    let key = Some("secret-key-123456");
    let wait = Duration::from_millis(20);
    let ask = |method: &str, path: &str, extra: &str| {
        let request = crate::wake::Request::parse(
            format!(
                "{method} {path} HTTP/1.1\r\nX-PenDevo-Proxy: secret-key-123456\r\n\
                 X-PenDevo-Project: shop\r\nX-PenDevo-Scheme: http\r\n{extra}\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
        crate::wake::answer(&request, key, &handle, &hub, wait).status()
    };

    // Refused: another site's Origin, a host that is not the project's, a start without
    // Origin, and no Host at all.
    assert_eq!(
        ask(
            "POST",
            "/__pendevo/start",
            "Host: shop.test\r\nOrigin: http://evil.test\r\n"
        ),
        403
    );
    assert_eq!(
        ask(
            "POST",
            "/__pendevo/start",
            "Host: shop.test\r\nOrigin: https://shop.test\r\n"
        ),
        403,
        "another scheme is another origin"
    );
    assert_eq!(
        ask(
            "POST",
            "/__pendevo/start",
            "Host: blog.test\r\nOrigin: http://blog.test\r\n"
        ),
        403
    );
    assert_eq!(ask("POST", "/__pendevo/start", "Host: shop.test\r\n"), 403);
    assert_eq!(ask("GET", "/__pendevo/status", ""), 403);
    assert_eq!(ask("GET", "/__pendevo/status", "Host: blog.test\r\n"), 403);
    // A request with Fetch metadata keeps the strict rule, whatever its Origin.
    assert_eq!(
        ask(
            "POST",
            "/__pendevo/start",
            "Host: shop.test\r\nOrigin: http://shop.test\r\nSec-Fetch-Site: cross-site\r\n"
        ),
        403
    );
    assert_eq!(
        ask(
            "POST",
            "/__pendevo/start",
            "Host: shop.test\r\nOrigin: http://shop.test\r\nSec-Fetch-Mode: cors\r\n"
        ),
        403,
        "Sec-Fetch-Mode without Sec-Fetch-Site is not the fallback"
    );
    assert!(
        commands.try_recv().is_err(),
        "a refused request sent a command"
    );

    // Answered: the status without Origin, and with the port in Host.
    assert_eq!(ask("GET", "/__pendevo/status", "Host: shop.test\r\n"), 200);
    assert_eq!(
        ask(
            "GET",
            "/__pendevo/status",
            "Host: shop.test:8080\r\nOrigin: http://shop.test:8080\r\n"
        ),
        200
    );
    assert!(commands.try_recv().is_err(), "status started the project");
    // The start with the page's own Origin.
    assert_eq!(
        ask(
            "POST",
            "/__pendevo/start",
            "Host: shop.test\r\nOrigin: http://shop.test\r\n"
        ),
        200
    );
    let sent: Vec<Command> = commands.try_iter().collect();
    assert!(
        matches!(sent.as_slice(), [Command::StartFromBrowser(id)] if *id == shop),
        "{sent:?}"
    );
    finish(core);
}

#[test]
fn a_queued_instance_shows_waiting_on_the_start_page() {
    let (mut core, build) = engine("wake-queued");
    add_instance(&mut core, &build, "redis-a", 16_465);
    add_instance(&mut core, &build, "redis-b", 16_466);
    let shop = add_project(&mut core, "shop", &["redis-a", "redis-b"], 18_112);

    core.start_from_browser(&shop);
    assert_eq!(busy(&core, "redis-a").as_deref(), Some("Starting"));
    assert_eq!(busy(&core, "redis-b"), None, "redis-b started out of turn");
    let published = snapshot(&mut core);
    let began = instance_started(&published, "redis-a").expect("no start time");
    let page = wake_status_at(&published, "shop", began + 2_000).unwrap();
    assert_eq!(page.state, WakeState::Starting);
    assert_eq!(page.parts[0].key, "instance:redis-a");
    assert_eq!(page.parts[0].state, PartState::Starting);
    assert_eq!(page.parts[0].elapsed_ms, Some(2_000));
    // redis-b waits for its turn: Waiting with no time on the page, Starting in the app.
    assert_eq!(page.parts[1].key, "instance:redis-b");
    assert_eq!(page.parts[1].state, PartState::Waiting);
    assert_eq!(page.parts[1].elapsed_ms, None);
    let queued = published
        .instances
        .iter()
        .find(|view| view.instance.name == "redis-b")
        .unwrap();
    assert!(queued.queued);
    assert_eq!(queued.status, crate::api::InstanceStatus::Starting);

    // Its turn comes: the page shows it Starting.
    instance_runs(&mut core, "redis-a");
    core.advance_start_queue();
    core.advance_link_waits();
    let page = wake_status_at(&snapshot(&mut core), "shop", 0).unwrap();
    assert_eq!(page.parts[1].state, PartState::Starting);
    finish(core);
}
