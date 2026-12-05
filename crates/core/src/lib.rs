//! PenDevo core: owns every process, file and Windows API call. The UI only reads
//! snapshots from it and sends commands to it.

// Rule 5 of the instructions: all `unsafe` lives in `platform::windows`.
#![deny(unsafe_code)]

pub mod api;
pub mod applog;
pub mod builds;
pub mod catalog;
pub mod certs;
#[cfg(windows)]
pub mod command_pipe;
pub mod databases;
pub mod diagnostics;
pub mod dns;
pub mod domains;
pub mod engine;
pub mod http_check;
pub mod leftovers;
pub mod logs;
pub mod node;
pub mod nrpt;
pub mod path_variable;
pub mod paths;
pub mod pendevo_command;
pub mod platform;
pub mod ports;
pub mod power;
pub mod process;
pub mod project;
pub mod runtime;
pub mod services;
pub mod setting_changes;
pub mod settings;
pub mod single_instance;
pub mod sync;
pub mod templates;
pub mod terminal_path;
pub mod tray;
pub mod update;
pub mod wordpress;
