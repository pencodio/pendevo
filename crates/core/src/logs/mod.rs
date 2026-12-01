//! Logs (spec: "Running and monitoring", "Log pipeline (performance)").
//!
//! Every process writes its stdout and stderr straight to its own file. This module only
//! reads those files for display (`tail`), cleans each line up for the log view while keeping
//! ANSI colours (`clean`), and keeps the files from growing without bound (`rotate`).

pub mod clean;
pub mod hints;
pub mod rotate;
pub mod tail;
