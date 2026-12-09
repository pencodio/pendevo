//! Where the code folder of a project deleted in a parked folder goes (roadmap 39.6). In a
//! parked folder the project is the folder: removing the project but keeping its folder would
//! bring it back at the next look, so Delete moves the folder to the Windows Recycle Bin, and
//! deletes it for good only when asked again after the Recycle Bin refused.
//!
//! The engine reaches the Recycle Bin through [`RecycleBin`], so its tests use a fake one and
//! never touch the real Recycle Bin.

use std::path::Path;

/// What moving a folder to the Recycle Bin came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recycled {
    /// The folder is in the Recycle Bin; it can be restored from there.
    Moved,
    /// The Recycle Bin would not take it (too large, a drive without one), so it was left
    /// where it is: nothing was deleted. The text says why.
    Refused(String),
    /// The move failed (a file in use, no access); the folder is still there.
    Failed(String),
}

/// The Recycle Bin, and the permanent delete asked for after it refused.
pub trait RecycleBin: Send + Sync {
    /// Moves a folder to the Recycle Bin. Never deletes it for good.
    ///
    /// * `folder` - the folder, an absolute path.
    ///
    /// Returns what happened.
    fn recycle(&self, folder: &Path) -> Recycled;

    /// Deletes a folder for good, with everything in it.
    ///
    /// * `folder` - the folder, an absolute path.
    ///
    /// Returns nothing once it is gone, or why it could not be deleted (part of it may be
    /// gone then).
    fn delete_permanently(&self, folder: &Path) -> Result<(), String>;
}

/// The Windows Recycle Bin, through the Shell's file operation with undo.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsRecycleBin;

impl RecycleBin for WindowsRecycleBin {
    #[cfg(windows)]
    fn recycle(&self, folder: &Path) -> Recycled {
        use crate::platform::windows::{RecycleOutcome, move_to_recycle_bin};
        match move_to_recycle_bin(folder) {
            RecycleOutcome::Moved => Recycled::Moved,
            RecycleOutcome::Refused(reason) => Recycled::Refused(reason),
            RecycleOutcome::Failed(reason) => Recycled::Failed(reason),
        }
    }

    #[cfg(not(windows))]
    fn recycle(&self, _folder: &Path) -> Recycled {
        Recycled::Refused("there is no Windows Recycle Bin on this system".to_owned())
    }

    fn delete_permanently(&self, folder: &Path) -> Result<(), String> {
        match std::fs::remove_dir_all(folder) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
