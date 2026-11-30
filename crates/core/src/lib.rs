//! PenDevo core: owns every process, file and Windows API call. The UI only reads
//! snapshots from it and sends commands to it.

// Rule 5 of the instructions: all `unsafe` lives in `platform::windows`.
#![deny(unsafe_code)]

pub mod platform;
