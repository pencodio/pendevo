//! Fixtures of the Services screens (3.1, 3.4): process ids, the Web proxy and Mailpit.

use pendevo_core::api::Snapshot;
use pendevo_core::catalog::ComponentKind;

use super::builders::{log_file, simple_builds};

/// The Services screens: process ids for the running projects, the proxy's
/// routes and reload time, Mailpit's message count and its two builds, and the proxy's two
/// log files.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn services(snapshot: &mut Snapshot, now: u64) {
    let numbers: [(&str, &str, u32); 11] = [
        ("joomla-demo", "apache", 4120),
        ("joomla-demo", "php-cgi", 4188),
        ("joomla-demo", "watch", 5212),
        ("shop-api", "nginx", 3340),
        ("shop-api", "php-cgi", 3398),
        ("shop-api", "vite", 3456),
        ("shop-api", "queue", 3502),
        ("shop-api", "schedule", 3518),
        ("shop-api", "reverb", 3530),
        ("docs-vite", "app", 7712),
        ("api-bun", "app", 6904),
    ];
    for view in &mut snapshot.projects {
        for process in &mut view.processes {
            let found = numbers.iter().find(|(project, key, _)| {
                view.project.name.as_str() == *project && process.key == *key
            });
            if let Some((_, _, pid)) = found {
                process.pid = Some(*pid);
            }
        }
    }
    snapshot.proxy.count = Some(10);
    snapshot.proxy.start_on_open = true;
    snapshot.proxy.last_reload_ms = Some(now - 2 * 60_000);
    snapshot.proxy.started_ms = Some(now - (4 * 60 + 19) * 60_000);
    snapshot.mailpit.count = Some(12);
    snapshot.mailpit.start_on_open = true;
    // Two Mailpit builds for the Build list (design updates AP.5).
    let mut mailpit = simple_builds(&[
        (ComponentKind::Mailpit, "1.27.10"),
        (ComponentKind::Mailpit, "1.26.2"),
    ]);
    snapshot.components.installed.append(&mut mailpit);
    let logs = snapshot.folders.paths().proxy_logs();
    let start = now - 2 * 60_000;
    let mut access = log_file(
        logs.join("access.log"),
        340_000,
        start,
        &[
            &[(
                "2026/11/30 07:58:02 [notice] 4120#2210: signal process started",
                Some(8),
            )],
            &[(
                "2026/11/30 07:58:02 [notice] 4120#2210: reconfiguring (12 routes)",
                Some(8),
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:58:10 +0700] \"GET / HTTP/1.1\" 200 5120 host=joomla-demo.localhost upstream=127.0.0.1:8080 0.042s",
                None,
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:58:11 +0700] \"GET /media/system/js/core.min.js HTTP/1.1\" 200 9312 host=joomla-demo.localhost 0.004s",
                None,
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:58:14 +0700] \"GET /_next/webpack-hmr HTTP/1.1\" 101 0 host=docs-vite.localhost upstream=127.0.0.1:3001",
                None,
            )],
            &[(
                "2026/11/30 07:59:40 [error] 4188#3020: *58 connect() failed (10061: No connection could be made) while connecting to upstream, host: \"shop-next.localhost\", upstream: \"http://127.0.0.1:3000/\"",
                Some(9),
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:07:59:40 +0700] \"GET / HTTP/1.1\" 502 157 host=shop-next.localhost upstream=127.0.0.1:3000 0.001s",
                None,
            )],
            &[(
                "127.0.0.1 - - [30/Nov/2026:08:01:03 +0700] \"POST /api/orders HTTP/1.1\" 201 88 host=shop-api.localhost upstream=127.0.0.1:8081 0.118s",
                None,
            )],
        ],
    );
    access.label = "access".to_owned();
    let mut errors = log_file(
        logs.join("error.log"),
        12_000,
        start,
        &[&[(
            "2026/11/30 07:59:40 [error] 4188#3020: *58 connect() failed (10061)",
            Some(9),
        )]],
    );
    errors.label = "errors".to_owned();
    snapshot.proxy.logs = vec![access, errors];
}
