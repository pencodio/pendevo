//! The hub's fan-out, run ids and stream limit (design updates BX 8).

use std::sync::Arc;
use std::time::Duration;

use super::{LiveEvent, LiveHub, Next, Subscription};

/// A short wait for an event that was sent already.
const SOON: Duration = Duration::from_millis(200);

/// Returns the next event of a subscription, failing when none came.
///
/// * `subscription` - the stream.
fn next_event(subscription: &Subscription) -> LiveEvent {
    match subscription.next(SOON) {
        Next::Event(event) => event,
        other => panic!("no event: {other:?}"),
    }
}

#[test]
fn every_open_page_of_a_project_gets_its_events_and_no_other_projects() {
    let hub = Arc::new(LiveHub::new());
    let first = LiveHub::subscribe(&hub, "blog").unwrap();
    let second = LiveHub::subscribe(&hub, "blog").unwrap();
    let other = LiveHub::subscribe(&hub, "shop").unwrap();
    assert_eq!(hub.connected("blog"), 2);
    assert_eq!(hub.connected("shop"), 1);
    assert_eq!(hub.open_streams(), 3);

    hub.publish_change(
        "blog",
        vec!["/wp-content/themes/x/style.css".to_owned()],
        false,
    );
    let expected = LiveEvent::Change {
        css: vec!["/wp-content/themes/x/style.css".to_owned()],
        reload: false,
    };
    assert_eq!(next_event(&first), expected);
    assert_eq!(next_event(&second), expected);
    assert_eq!(other.next(Duration::from_millis(20)), Next::Quiet);

    hub.publish_off("shop");
    assert_eq!(next_event(&other), LiveEvent::Off);
    assert_eq!(first.next(Duration::from_millis(20)), Next::Quiet);

    drop(second);
    assert_eq!(hub.connected("blog"), 1);
    assert_eq!(hub.open_streams(), 2);
    // A project nobody watches takes events without harm.
    hub.publish_change("nobody", Vec::new(), true);
}

#[test]
fn a_run_gets_a_new_id_and_its_end_an_empty_one() {
    let hub = Arc::new(LiveHub::new());
    let before = LiveHub::subscribe(&hub, "blog").unwrap();
    assert_eq!(before.first_run(), "");
    assert_eq!(before.project(), "blog");

    let run = hub.begin_run("blog");
    assert!(!run.is_empty());
    assert_eq!(hub.run_of("blog"), run);
    assert_eq!(next_event(&before), LiveEvent::Hello { run: run.clone() });

    // A page that opens during the run starts with its id.
    let during = LiveHub::subscribe(&hub, "blog").unwrap();
    assert_eq!(during.first_run(), run);

    hub.end_run("blog");
    assert_eq!(hub.run_of("blog"), "");
    assert_eq!(next_event(&before), LiveEvent::Hello { run: String::new() });
    assert_eq!(next_event(&during), LiveEvent::Hello { run: String::new() });
    // The same state again sends nothing.
    hub.end_run("blog");
    assert_eq!(during.next(Duration::from_millis(20)), Next::Quiet);

    let again = hub.begin_run("blog");
    assert_ne!(again, run, "a new run kept the old id");
    assert_eq!(next_event(&during), LiveEvent::Hello { run: again });
    assert_eq!(hub.run_of("unknown"), "");
}

#[test]
fn no_more_streams_open_than_the_limit_over_all_projects() {
    let hub = Arc::new(LiveHub::with_limit(2));
    let first = LiveHub::subscribe(&hub, "blog").unwrap();
    let _second = LiveHub::subscribe(&hub, "shop").unwrap();
    assert!(LiveHub::subscribe(&hub, "blog").is_none());
    assert!(LiveHub::subscribe(&hub, "other").is_none());
    drop(first);
    assert!(LiveHub::subscribe(&hub, "other").is_some());
    assert_eq!(super::MAX_STREAMS, 64);
    assert_eq!(LiveHub::new().limit, 64);
}

#[test]
fn closing_the_hub_ends_every_stream() {
    let hub = Arc::new(LiveHub::new());
    let open = LiveHub::subscribe(&hub, "blog").unwrap();
    hub.close();
    assert_eq!(open.next(SOON), Next::Closed);
    assert!(LiveHub::subscribe(&hub, "blog").is_none());
}

#[test]
fn events_are_written_as_server_sent_events() {
    assert_eq!(
        LiveEvent::Hello {
            run: "19a-1".to_owned()
        }
        .to_sse(),
        "event: hello\ndata: {\"run\":\"19a-1\"}\n\n"
    );
    assert_eq!(
        LiveEvent::Change {
            css: vec!["/css/a \"b\".css".to_owned()],
            reload: false
        }
        .to_sse(),
        "event: change\ndata: {\"css\":[\"/css/a \\\"b\\\".css\"],\"reload\":false}\n\n"
    );
    assert_eq!(
        LiveEvent::Change {
            css: Vec::new(),
            reload: true
        }
        .to_sse(),
        "event: change\ndata: {\"css\":[],\"reload\":true}\n\n"
    );
    assert_eq!(LiveEvent::Off.to_sse(), "event: off\ndata: {}\n\n");
}
