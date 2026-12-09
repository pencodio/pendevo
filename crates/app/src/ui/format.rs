// Every screen: short texts built from numbers (versions, times, sizes).

//! Formatting helpers shared by the pages.

use pendevo_core::api::{
    Components, InstalledComponent, ProcessState, ProjectStatus, ProjectView, TaskKind,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::project::{JsEngine, Runtime, Template};
use pendevo_core::settings::WebServerKind;

/// Returns the first `parts` dot-separated parts of a version ("8.3.28", 2 → "8.3").
///
/// * `version` - the full version.
/// * `parts` - how many parts to keep.
pub fn short_version(version: &str, parts: usize) -> String {
    version
        .split('.')
        .take(parts)
        .collect::<Vec<&str>>()
        .join(".")
}

/// Returns the runtime chip of a project: "PHP 8.3", "Node 22" or "Bun 1.3".
///
/// * `runtime` - the project's runtime.
/// * `components` - the installed builds, to read the version a build id pins.
pub fn runtime_label(runtime: &Runtime, components: &Components) -> String {
    match runtime {
        Runtime::Php(php) => format!(
            "PHP {}",
            short_version(&components.version_of(ComponentKind::Php, &php.php), 2)
        ),
        Runtime::Js(js) => match js.engine {
            JsEngine::Node => format!(
                "Node {}",
                short_version(&components.version_of(ComponentKind::Node, &js.version), 1)
            ),
            JsEngine::Bun => format!(
                "Bun {}",
                short_version(&components.version_of(ComponentKind::Bun, &js.version), 2)
            ),
        },
    }
}

/// Returns the value a version dropdown saves for a build: its id, or its version when it
/// has none.
///
/// * `build` - the build.
pub fn build_pin(build: &InstalledComponent) -> String {
    build.id.clone().unwrap_or_else(|| build.version.clone())
}

/// Returns the name of a web server.
///
/// * `kind` - the web server.
pub fn web_server_name(kind: WebServerKind) -> &'static str {
    match kind {
        WebServerKind::Apache => "Apache",
        WebServerKind::Nginx => "Nginx",
    }
}

/// Returns the name of a template.
///
/// * `template` - the template.
pub fn template_name(template: Template) -> &'static str {
    match template {
        Template::Blank => "Blank",
        Template::Joomla => "Joomla",
        Template::WordPress => "WordPress",
        Template::Laravel => "Laravel",
        Template::NextJs => "Next.js",
        Template::Nuxt => "Nuxt",
        Template::Vite => "Vite",
        Template::Existing => "Existing",
    }
}

/// Returns the Server column of a project: the web server of a PHP project, otherwise the
/// framework (or the template when no framework was detected).
///
/// * `view` - the project.
pub fn server_label(view: &ProjectView) -> String {
    match &view.project.runtime {
        Runtime::Php(php) => web_server_name(php.web_server.kind).to_owned(),
        Runtime::Js(_) => match &view.framework {
            Some(framework) => framework.clone(),
            None => template_name(view.project.template).to_owned(),
        },
    }
}

/// Returns the status word of a project.
///
/// * `status` - the status.
pub fn status_word(status: ProjectStatus) -> &'static str {
    match status {
        ProjectStatus::Stopped => "Stopped",
        ProjectStatus::NotSetUp => "Not set up",
        ProjectStatus::Starting => "Starting",
        ProjectStatus::Running => "Running",
        ProjectStatus::Stopping => "Stopping",
        ProjectStatus::Crashed => "Crashed",
        ProjectStatus::InTerminal => "In terminal",
    }
}

/// Returns the short name of a JavaScript engine for tab hints ("Node", "Bun").
///
/// * `engine` - the engine.
pub fn engine_label(engine: JsEngine) -> &'static str {
    match engine {
        JsEngine::Node => "Node",
        JsEngine::Bun => "Bun",
    }
}

/// Returns the full name of a JavaScript engine ("Node.js", "Bun").
///
/// * `engine` - the engine.
pub fn engine_full_name(engine: JsEngine) -> &'static str {
    match engine {
        JsEngine::Node => "Node.js",
        JsEngine::Bun => "Bun",
    }
}

/// Returns a file size: "640 KB", "1.2 MB", "32 MB".
///
/// * `bytes` - the size in bytes.
pub fn file_size(bytes: u64) -> String {
    let kilobytes = bytes as f64 / 1024.0;
    if kilobytes < 1024.0 {
        return format!("{} KB", whole_number(kilobytes.ceil().max(1.0)));
    }
    let megabytes = kilobytes / 1024.0;
    if megabytes < 10.0 {
        format!("{megabytes:.1} MB")
    } else {
        format!("{} MB", whole_number(megabytes.round()))
    }
}

/// Returns an instance's short name, as the Databases list shows it: "MySQL 8.4".
///
/// * `instance` - the instance.
/// * `components` - the installed builds, to read the version a build id pins.
pub fn instance_label(instance: &Instance, components: &Components) -> String {
    format!(
        "{} {}",
        engine_name(instance.engine),
        short_version(
            &components.version_of(instance.engine.component(), &instance.version),
            2
        )
    )
}

/// Returns a date as "Nov 29", in UTC.
///
/// * `at_ms` - milliseconds since 1970.
pub fn month_day(at_ms: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (_, month, day) = pendevo_core::clock::civil_date(at_ms / 86_400_000);
    format!("{} {day}", MONTHS[usize::try_from(month - 1).unwrap_or(0)])
}

/// Returns a release date given as `YYYY-MM-DD` as "Dec 4, 2026".
///
/// * `date` - the date, as GitHub gives it.
///
/// Returns the date, or the text as it is when it is not such a date.
pub fn release_date(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<&str> = date.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return date.to_owned();
    };
    let month = month
        .parse::<usize>()
        .ok()
        .filter(|month| (1..=12).contains(month));
    match (month, day.parse::<u32>()) {
        (Some(month), Ok(day)) => format!("{} {day}, {year}", MONTHS[month - 1]),
        _ => date.to_owned(),
    }
}

/// Returns when something happened as "today at 14:05", or "Dec 3 at 14:05" on another day,
/// in UTC.
///
/// * `at_ms` - when it happened, milliseconds since 1970.
/// * `now_ms` - the time now, milliseconds since 1970.
pub fn day_and_time(at_ms: u64, now_ms: u64) -> String {
    let day = if at_ms / 86_400_000 == now_ms / 86_400_000 {
        "today".to_owned()
    } else {
        month_day(at_ms)
    };
    format!("{day} at {}", clock(at_ms))
}

/// Returns the time of day as "07:41", in UTC.
///
/// * `at_ms` - milliseconds since 1970.
///
/// Returns the hours and minutes.
pub fn clock(at_ms: u64) -> String {
    let minutes = (at_ms / 60_000) % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Returns the word for a service state: "Running", "Stopped", "Crashed".
///
/// * `state` - the state.
///
/// Returns the word, capitalised.
pub fn process_state_word(state: &ProcessState) -> &'static str {
    match state {
        ProcessState::Stopped | ProcessState::Skipped => "Stopped",
        ProcessState::Waiting { .. } => "Waiting",
        ProcessState::Starting => "Starting",
        ProcessState::Running => "Running",
        ProcessState::Stopping => "Stopping",
        ProcessState::Crashed { .. } => "Crashed",
        ProcessState::Done { .. } => "Done",
        ProcessState::Failed { .. } => "Failed",
    }
}

/// Returns the name of a database engine.
///
/// * `engine` - the engine.
pub fn engine_name(engine: Engine) -> &'static str {
    engine.display_name()
}

/// Returns how long ago something happened: "just now", "2 minutes ago", "3 hours ago".
///
/// * `at_ms` - when it happened, milliseconds since 1970.
/// * `now_ms` - the current time, milliseconds since 1970.
pub fn ago(at_ms: u64, now_ms: u64) -> String {
    let seconds = now_ms.saturating_sub(at_ms) / 1000;
    if seconds < 60 {
        return "just now".to_owned();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{} ago", plural(minutes, "minute"));
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{} ago", plural(hours, "hour"));
    }
    format!("{} ago", plural(hours / 24, "day"))
}

/// Returns a duration as "38 s", "4 min" or "2 h 5 min".
///
/// * `milliseconds` - the duration.
pub fn duration(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes} min");
    }
    format!("{} h {} min", minutes / 60, minutes % 60)
}

/// Returns a time spent as a stopwatch shows it: "0:07", "2:31", "1:02:31".
///
/// * `milliseconds` - the time spent.
pub fn stopwatch(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}:{:02}", seconds % 60);
    }
    format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
}

/// Returns an instance's status in words with, while it comes up, the time spent:
/// "Starting · 2:31", "Running". A repaint follows each second while the time shows.
///
/// * `ui` - asks for the repaint.
/// * `view` - the instance.
/// * `separator` - between the word and the time: " · " on the tag, " " in a chip that
///   has a dot already.
pub fn instance_status_text(
    ui: &eframe::egui::Ui,
    view: &pendevo_core::api::InstanceView,
    separator: &str,
) -> String {
    let word = view.status.word();
    match view.started_ms {
        Some(started) if view.status.is_coming_up() => {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
            format!(
                "{word}{separator}{}",
                stopwatch(now_ms().saturating_sub(started))
            )
        }
        _ => word.to_owned(),
    }
}

/// Returns "1 minute" or "2 minutes".
///
/// * `count` - the number.
/// * `word` - the singular word.
pub fn plural(count: u64, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// Returns a download size in whole megabytes ("32 MB"), at least 1 MB.
///
/// * `bytes` - the size.
pub fn megabytes(bytes: u64) -> String {
    let whole = whole_number((bytes as f64 / 1_000_000.0).round());
    format!("{} MB", whole.max(1))
}

/// Returns a fraction as a whole percent: 0.425 gives 43.
///
/// * `fraction` - the share, where 1.0 is 100 %. A scale factor such as 1.25 works too.
///
/// Returns the percent, rounded; 0 for a negative or invalid fraction.
pub fn percent(fraction: f32) -> u32 {
    let value = (fraction * 100.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a float-to-integer cast saturates, which is what a percent label wants"
    )]
    let percent = value as u32;
    percent
}

/// Converts an already rounded size or count to an integer.
///
/// * `value` - the number, without a fraction.
///
/// Returns the number; 0 for a negative or invalid value.
fn whole_number(value: f64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a float-to-integer cast saturates, which is what a size label wants"
    )]
    let whole = value as u64;
    whole
}

/// A fixed "now" for design previews and snapshot tests; 0 means the real clock.
#[cfg(any(test, feature = "design-preview"))]
static FROZEN_NOW_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Makes [`now_ms`] return a fixed time, so pictures of the fixtures never change.
///
/// * `milliseconds` - the time to return, milliseconds since 1970.
#[cfg(any(test, feature = "design-preview"))]
pub fn freeze_clock(milliseconds: u64) {
    FROZEN_NOW_MS.store(milliseconds, std::sync::atomic::Ordering::Relaxed);
}

/// Returns today's date (UTC) as "YYYY-MM-DD", for the end-of-life marks. It follows
/// [`now_ms`], so the fixtures' frozen clock fixes it too.
pub fn today() -> String {
    pendevo_core::catalog::refresh::date_from_unix(now_ms() / 1000)
}

/// Returns the time now in milliseconds since 1970.
pub fn now_ms() -> u64 {
    #[cfg(any(test, feature = "design-preview"))]
    {
        let frozen = FROZEN_NOW_MS.load(std::sync::atomic::Ordering::Relaxed);
        if frozen != 0 {
            return frozen;
        }
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Returns what a running task does, for the lists of Quit PenDevo? and the closing view:
/// "Installing MySQL 8.4.13", "Creating project shop".
///
/// * `kind` - the task.
pub fn task_title(kind: &TaskKind) -> String {
    match kind {
        TaskKind::Install {
            kind,
            version,
            arch,
        } => match arch {
            pendevo_core::builds::Arch::X64 => {
                format!("Installing {} {version}", kind.display_name())
            }
            pendevo_core::builds::Arch::X86 => {
                format!("Installing {} {version} (x86)", kind.display_name())
            }
        },
        TaskKind::CreateProject { name } => format!("Creating project {name}"),
        TaskKind::Backup { instance, database } => {
            format!("Backing up {database} on {instance}")
        }
        TaskKind::DropDatabase { instance, database } => {
            format!("Dropping {database} on {instance}")
        }
        TaskKind::Import {
            instance, database, ..
        } => format!("Importing into {database} on {instance}"),
        TaskKind::RefreshCatalog => "Checking for new versions".to_owned(),
        TaskKind::CheckForUpdates => "Checking for updates".to_owned(),
        TaskKind::DownloadUpdate { version } => format!("Downloading PenDevo {version}"),
        TaskKind::Xdebug { php, .. } => format!("Downloading Xdebug for PHP {php}"),
        TaskKind::PeclExtension { php, extension } => {
            format!("Installing the {extension} extension for {php}")
        }
        TaskKind::ConnectCloudflare => "Connecting Cloudflare".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopwatch_shows_minutes_and_seconds() {
        assert_eq!(stopwatch(7_400), "0:07");
        assert_eq!(stopwatch(151_000), "2:31");
        assert_eq!(stopwatch(3_751_000), "1:02:31");
    }

    #[test]
    fn versions_are_shortened() {
        assert_eq!(short_version("8.3.28", 2), "8.3");
        assert_eq!(short_version("22.21.1", 1), "22");
        assert_eq!(short_version("8", 2), "8");
    }

    #[test]
    fn times_read_naturally() {
        assert_eq!(ago(0, 30_000), "just now");
        assert_eq!(ago(0, 60_000), "1 minute ago");
        assert_eq!(ago(0, 125_000), "2 minutes ago");
        assert_eq!(ago(0, 7_200_000), "2 hours ago");
        assert_eq!(duration(38_000), "38 s");
    }
}
