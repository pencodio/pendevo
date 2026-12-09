//! Services and their lifecycle.

#[cfg(windows)]
pub mod group;
pub mod state;
#[cfg(windows)]
pub mod supervisor;
