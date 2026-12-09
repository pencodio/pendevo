//! PenDevo's own log, `<data>\logs\pendevo.log` (spec: Stack → Logging; Diagnostics). Every
//! service state change, every toast and a panic go there, one line each. Copy diagnostics
//! reads its error lines back.

use std::fs::OpenOptions;
use std::io;
use std::sync::Mutex;

use crate::logs::rotate::rotate_if_over;
use crate::paths::Paths;
use crate::settings::Settings;

/// Returns the size at which the log is moved to `pendevo.1.log`: Settings › General › max
/// log size, as for every other log (roadmap 41.7). While PenDevo runs, the engine's log
/// watcher checks it with the other logs.
///
/// * `paths` - the app folders.
///
/// Returns the limit in bytes; the default setting when the settings cannot be read.
pub fn size_limit(paths: &Paths) -> u64 {
    let settings = Settings::load(paths.data()).unwrap_or_default();
    u64::from(settings.max_log_size_mb) * 1024 * 1024
}

/// Opens the log and routes `tracing` events and panics to it. Call once, early in `main`.
/// A log over the max log size set in Settings is moved to `pendevo.1.log` first.
///
/// * `paths` - the app folders.
///
/// Returns an error when the log cannot be opened; PenDevo then runs without it.
pub fn init(paths: &Paths) -> io::Result<()> {
    let path = paths.app_log();
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    rotate_if_over(&path, size_limit(paths))?;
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
    tracing::info!("PenDevo {} started", crate::VERSION);
    Ok(())
}

/// Writes one INFO line to the log, for the app crate, which does not use `tracing` itself.
///
/// * `line` - the text.
pub fn info(line: &str) {
    tracing::info!("{line}");
}
