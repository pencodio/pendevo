//! PenDevo's own updates (roadmap milestone 27): release zips from GitHub Releases, checked
//! against the release's manifest, put in place of the running files, and a restart that goes
//! back by itself when the new version does not start.

pub mod age;
pub mod check;
pub mod install;
pub mod manifest;
pub mod restart;
