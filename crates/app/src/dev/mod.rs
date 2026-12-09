//! Design preview (only with `--features design-preview`): the sample data of the design
//! screens and `--preview <screen> --screenshot <file.png>`. Never part of a release build.
//! Tests use the fixtures only.

pub mod fixtures;
#[cfg(feature = "design-preview")]
pub mod png;
#[cfg(feature = "design-preview")]
pub mod preview;
pub mod tray_menu;
