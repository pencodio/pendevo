//! PenDevo core: owns every process, file and Windows API call. The UI only reads
//! snapshots from it and sends commands to it.

// Rule 5 of the instructions: all `unsafe` lives in `platform::windows`.
#![deny(unsafe_code)]

/// The running PenDevo's version, for example `0.2.0`: the workspace version from
/// `Cargo.toml`. Builds with the `release-test` feature take `PENDEVO_TEST_VERSION` instead
/// when it is set at build time, so the self-update test can make a newer version.
pub const VERSION: &str = version();

/// Returns the running PenDevo's version (see [`VERSION`]).
const fn version() -> &'static str {
    #[cfg(feature = "release-test")]
    if let Some(version) = option_env!("PENDEVO_TEST_VERSION") {
        return version;
    }
    env!("CARGO_PKG_VERSION")
}

/// The day this PenDevo was released, `YYYY-MM-DD`: `PENDEVO_RELEASE_DATE` at build time, which
/// `scripts/make-release.ps1` sets. `None` in a build without it (a developer's build), which
/// never shows the old build notice. Read it through [`update::age::release_date`].
pub const RELEASE_DATE: Option<&str> = option_env!("PENDEVO_RELEASE_DATE");

pub mod api;
pub mod applog;
pub mod builds;
pub mod catalog;
pub mod certs;
pub mod clock;
#[cfg(windows)]
pub mod command_pipe;
pub mod databases;
pub mod diagnostics;
pub mod dns;
pub mod domains;
pub mod engine;
pub mod exe_warmup;
pub mod folder_warnings;
pub mod http_check;
pub mod leftovers;
pub mod live;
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
pub mod project_check;
pub mod recycle_bin;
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
pub mod wake;
pub mod wordpress;
