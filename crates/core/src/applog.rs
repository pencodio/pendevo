//! PenDevo's own log, `<data>\logs\pendevo.log` (spec: Stack → Logging; Diagnostics). Every
//! service state change, every toast and a panic go there, one line each. Copy diagnostics
//! reads its error lines back.

use std::fs::OpenOptions;
use std::io;
use std::sync::Mutex;

use crate::logs::rotate::rotate_if_over;
use crate::paths::Paths;

/// The size at which the log is moved to `pendevo.1.log` when PenDevo starts.
const MAX_SIZE: u64 = 10 * 1024 * 1024;

/// Opens the log and routes `tracing` events and panics to it. Call once, early in `main`.
///
/// * `paths` - the app folders.
///
/// Returns an error when the log cannot be opened; PenDevo then runs without it.
pub fn init(paths: &Paths) -> io::Result<()> {
    let path = paths.app_log();
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    rotate_if_over(&path, MAX_SIZE)?;
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    let installed = tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .try_init();
    if installed.is_err() {
        return Err(io::Error::other("a log is already set up"));
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        previous(info);
    }));
    tracing::info!("PenDevo {} started", env!("CARGO_PKG_VERSION"));
    Ok(())
}

/// Writes one INFO line to the log, for the app crate, which does not use `tracing` itself.
///
/// * `line` - the text.
pub fn info(line: &str) {
    tracing::info!("{line}");
}
