//! A fresh project check for the command pipe's answers (roadmap 37.5). The engine checks a
//! project on Start, when watched files change and when its page opens, so its snapshot can
//! miss a change to a file it does not watch (`composer.json`, `package.json`). Before
//! `pendevo describe` and a failed `pendevo start` answer, the project is checked once more.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use crate::api::{Command, CoreHandle, Snapshot};
use crate::command_pipe::answers::find_project;

/// How long the answer waits for the engine to check the project; past it, the answer uses
/// the last check.
const CHECK_WAIT: Duration = Duration::from_secs(3);

/// How often the snapshot is read while waiting for the one that holds the check.
const POLL: Duration = Duration::from_millis(20);

/// Has the engine check a project again and returns a snapshot that holds the result.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `name` - the project's name.
///
/// Returns the snapshot with the fresh check, or the latest one when the project is not
/// there or the engine did not answer in time.
pub(super) fn checked_snapshot(
    core: &CoreHandle,
    snapshot: &Snapshot,
    name: &str,
) -> Arc<Snapshot> {
    let Ok(view) = find_project(snapshot, name) else {
        return core.snapshot();
    };
    let (done, reply) = channel();
    core.send(Command::CheckProjectNow {
        project: view.project.name.clone(),
        done,
    });
    let deadline = Instant::now() + CHECK_WAIT;
    let Ok(version) = reply.recv_timeout(CHECK_WAIT) else {
        return core.snapshot();
    };
    loop {
        let latest = core.snapshot();
        if latest.version >= version || Instant::now() >= deadline {
            return latest;
        }
        std::thread::sleep(POLL);
    }
}
