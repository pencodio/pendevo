//! `pendevo live`: prints live reload's setting and state for a PHP project, or turns it on or
//! off as the switch on the Behaviour tab and Save do (roadmap 43.6, design updates BX 11).

use super::{SAVE_WAIT, save_project};
use crate::api::{CoreHandle, Snapshot};
use crate::command_pipe::answers::{find_project, live_reload_use, live_status};
use crate::command_pipe::protocol::{Failure, LiveStatus};

/// Prints live reload's state for a project, or turns it on or off. The save is based on the
/// project as this request read it, so a change made elsewhere in the meantime is refused
/// instead of put back (roadmap 42.4). Saving the switch reloads the Web proxy's route and
/// restarts nothing.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `project` - the project.
/// * `on` - `Some(true)` turns live reload on, `Some(false)` off, `None` only prints.
///
/// Returns the state after the change, or why nothing was changed (a Node.js or Bun project
/// has no live reload).
pub(in crate::command_pipe) fn project_live(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    on: Option<bool>,
) -> Result<LiveStatus, Failure> {
    let view = find_project(snapshot, project)?;
    let Some(current) = live_reload_use(view) else {
        // `live_status` refuses a Node.js or Bun project with the message of BX 11.
        return live_status(view, None);
    };
    let name = view.name().to_owned();
    let Some(wanted) = on else {
        return live_status(view, None);
    };
    if wanted == current {
        let word = if current { "on" } else { "off" };
        let lead = format!("Nothing changed: live reload was {word} already.");
        return live_status(view, Some(&lead));
    }
    let old = view.project.clone();
    let mut changed = old.clone();
    changed.behaviour.live_reload = wanted;
    let deadline = crate::command_pipe::deadline_after(SAVE_WAIT);
    // The switch restarts nothing, so there is no restart to wait for.
    save_project(core, changed, &old, false, deadline, SAVE_WAIT)?;
    let snapshot = core.snapshot();
    let view = find_project(&snapshot, &name)?;
    let lead = if wanted {
        "Turned live reload on."
    } else {
        "Turned live reload off."
    };
    live_status(view, Some(lead))
}
