//! One PenDevo per data folder (spec: "Single instance"): a named mutex per root folder. A
//! second start shows the first window instead of starting a rival supervisor.

use sha2::{Digest, Sha256};

use crate::paths::Paths;
use crate::platform::windows::{NamedMutex, bring_window_to_front, named_mutex};

/// The file the first instance writes its process ID to.
const PID_FILE: &str = "pendevo.pid";

/// Held by the first instance for as long as it runs.
#[derive(Debug)]
pub struct InstanceLock {
    _mutex: NamedMutex,
}

/// Returns the mutex name for a root folder, `Local\\PenDevo-<16 hex digits>`. The folder is
/// compared without case, as Windows does.
///
/// * `paths` - the app folders.
pub fn mutex_name(paths: &Paths) -> String {
    let root = paths.root().to_string_lossy().to_lowercase();
    let digest = Sha256::digest(root.trim_end_matches('\\').as_bytes());
    let mut hex = String::new();
    for byte in digest.iter().take(8) {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!("Local\\PenDevo-{hex}")
}

/// Claims the single-instance lock and records this process's ID for a later second start.
///
/// * `paths` - the app folders.
///
/// Returns the lock when this is the first PenDevo for the folder, `None` when another one
/// runs, or the OS error (the caller then runs without the lock).
pub fn claim(paths: &Paths) -> std::io::Result<Option<InstanceLock>> {
    let (mutex, created) = named_mutex(&mutex_name(paths))?;
    if !created {
        return Ok(None);
    }
    let run = paths.run();
    std::fs::create_dir_all(&run)?;
    std::fs::write(run.join(PID_FILE), std::process::id().to_string())?;
    Ok(Some(InstanceLock { _mutex: mutex }))
}

/// Brings the window of the PenDevo that already runs to the front.
///
/// * `paths` - the app folders.
///
/// Returns whether its window was found.
pub fn show_first(paths: &Paths) -> bool {
    let Ok(text) = std::fs::read_to_string(paths.run().join(PID_FILE)) else {
        return false;
    };
    let Ok(pid) = text.trim().parse::<u32>() else {
        return false;
    };
    bring_window_to_front(&[pid])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_claim_for_a_folder_fails_until_the_first_ends() {
        let root = std::env::temp_dir().join(format!("pendevo-instance-{}", std::process::id()));
        let paths = Paths::at(&root);
        let first = claim(&paths).unwrap();
        assert!(first.is_some());
        assert!(claim(&paths).unwrap().is_none());
        let other = Paths::at(&root.join("other"));
        assert!(claim(&other).unwrap().is_some());
        drop(first);
        assert!(claim(&paths).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_name_ignores_case() {
        let lower = mutex_name(&Paths::at(std::path::Path::new("d:\\pendevo")));
        let upper = mutex_name(&Paths::at(std::path::Path::new("D:\\PenDevo\\")));
        assert_eq!(lower, upper);
        assert!(lower.starts_with("Local\\PenDevo-"));
    }
}
