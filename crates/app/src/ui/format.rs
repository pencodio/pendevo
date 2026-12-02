// Every screen: short texts built from numbers (versions, times, sizes).

//! Formatting helpers shared by the pages.

use pendevo_core::api::{Components, InstalledComponent, ProcessState, ProjectStatus, ProjectView};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::instance::{Engine, Instance};
use pendevo_core::project::{JsEngine, Runtime, Template, WebServer};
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

/// Returns a web server with its short version: "Nginx 1.30".
///
/// * `web_server` - the web server of a PHP project.
/// * `components` - the installed builds, to read the version a build id pins.
pub fn web_server_label(web_server: &WebServer, components: &Components) -> String {
    let kind = server_component(web_server.kind);
    format!(
        "{} {}",
        web_server_name(web_server.kind),
        short_version(&components.version_of(kind, &web_server.version), 2)
    )
}

/// Returns the component of a web server.
///
/// * `kind` - Apache or Nginx.
pub fn server_component(kind: WebServerKind) -> ComponentKind {
    match kind {
        WebServerKind::Apache => ComponentKind::Apache,
        WebServerKind::Nginx => ComponentKind::Nginx,
    }
}

/// Returns how a version dropdown names a build: its version, and its folder name too when
/// another usable build has the same version ("8.4.15 · php84-custom-pecl").
///
/// * `components` - the installed builds.
/// * `build` - the build.
pub fn build_label(components: &Components, build: &InstalledComponent) -> String {
    let twins = components
        .usable_builds(build.kind)
        .iter()
        .filter(|other| other.version == build.version)
        .count();
    if twins > 1 && build.folder_name == build.version {
        // A folder named after the bare version comes from an older PenDevo.
        format!("{} · older install", build.version)
    } else if twins > 1 {
        format!("{} · {}", build.version, build.folder_name)
    } else {
        build.version.clone()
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
    let (_, month, day) = civil_date(at_ms / 86_400_000);
    format!("{} {day}", MONTHS[usize::try_from(month - 1).unwrap_or(0)])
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

/// Returns the year, month (1 to 12) and day of a count of days since 1970-01-01.
///
/// * `days` - days since 1970-01-01.
fn civil_date(days: u64) -> (u64, u64, u64) {
    // Howard Hinnant's days-to-civil algorithm, for dates after 1970.
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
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

#[cfg(test)]
mod tests {
    use super::*;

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

#[cfg(all(test, feature = "design-preview"))]
mod build_label_tests {
    use super::*;

    #[test]
    fn two_builds_of_one_version_show_their_folder_names() {
        let snapshot = crate::dev::fixtures::snapshot("3.2");
        let components = &snapshot.components;
        let labels: Vec<String> = components
            .usable_builds(ComponentKind::Php)
            .into_iter()
            .map(|build| build_label(components, build))
            .collect();
        assert!(
            labels.contains(&"8.4.15 · php84-custom-pecl".to_owned()),
            "{labels:?}"
        );
        assert!(labels.contains(&"8.4.16".to_owned()), "{labels:?}");
    }
}
