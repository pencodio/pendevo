//! The component commands over the command pipe (roadmap 22.8a): `pendevo components list`,
//! `install`, `rescan` and `refresh`, and `pendevo ext` for a project's PHP extensions. Each
//! sends the command the app sends and follows the snapshot until the work ends; nothing here
//! does the work itself.
//!
//! A version PenDevo does not list makes `pendevo components install`, `pendevo create` and
//! `pendevo config` check that component's official source once before they give up, and
//! the failure then tells three cases apart: the source does not offer it (`not_found`), the
//! source answered with an error (`source_failed`), or it could not be reached (`offline`).

use std::time::{Duration, Instant};

use crate::api::{
    Command, CoreHandle, InstalledComponent, ProjectStatus, Snapshot, SourceCheck, SourceState,
    TaskKind, TaskState,
};
use crate::builds::detect::Health;
use crate::catalog::refresh::{REFRESHED_KINDS, source_site};
use crate::catalog::{ComponentKind, compare_versions, lifecycle};
use crate::command_pipe::answers::find_project;
use crate::command_pipe::projects::{install_release, save_project};
use crate::command_pipe::protocol::{
    CatalogCheck, ComponentEntry, ComponentList, DownloadEntry, ExtensionChange, ExtensionEntry,
    ExtensionList, Failure, FailureKind, InstalledBuild, InstalledEntry, PeclEntry, Progress,
    RescanOutcome, SourceFailure, SourceLine,
};
use crate::command_pipe::server::closing_failure;
use crate::command_pipe::{failed, still_running};
use crate::project::Runtime;
use crate::templates::choices::{VersionMatch, match_version, version_matches};

/// How often the snapshot is checked while waiting.
const POLL: Duration = Duration::from_millis(100);

/// How long the app may take to start a check or a scan it was sent.
const START_WAIT: Duration = Duration::from_secs(10);

/// Returns the word the components commands take for a component: `node`, `mongodb-tools`.
///
/// * `kind` - the component.
pub fn kind_word(kind: ComponentKind) -> &'static str {
    kind.folder_name()
}

/// Returns whether a release is end of life on a day, from the catalog.
///
/// * `snapshot` - the catalog.
/// * `kind` - the component.
/// * `version` - the version.
/// * `today` - the day, "YYYY-MM-DD".
fn end_of_life(snapshot: &Snapshot, kind: ComponentKind, version: &str, today: &str) -> bool {
    snapshot.components.catalog.iter().any(|release| {
        release.kind == kind && release.version == version && release.is_end_of_life(today)
    })
}

/// Says why a build folder cannot be used, and what to do.
///
/// * `build` - the build.
fn problem_of(build: &InstalledComponent) -> Option<String> {
    match &build.health {
        Health::Ready if build.id.is_some() => None,
        Health::Ready => {
            Some("PenDevo cannot tell its version; run pendevo components rescan.".to_owned())
        }
        Health::CantRun { dll, runtime, arch } => {
            let missing = if dll.is_empty() {
                String::new()
            } else {
                format!(" ({dll} is missing)")
            };
            Some(format!(
                "Cannot run: it needs the {} {} runtime{missing}. Install it from Microsoft, \
                 then run pendevo components rescan.",
                runtime.label(),
                arch.label()
            ))
        }
        Health::NotRecognised { reason } => Some(format!("Not recognised: {reason}.")),
        Health::VersionUnknown => Some(
            "PenDevo cannot tell its version; rename the folder to include it, then run \
             pendevo components rescan."
                .to_owned(),
        ),
        Health::MainFileMissing => {
            Some("Its main program is gone; install it again or remove the folder.".to_owned())
        }
    }
}

/// Builds the answer of `pendevo components list`.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `kind` - one component, or `None` for every one.
pub(super) fn component_list(snapshot: &Snapshot, kind: Option<ComponentKind>) -> ComponentList {
    component_list_on(snapshot, kind, &lifecycle::today())
}

/// Builds the answer of `pendevo components list` with the end-of-life marks of a given day.
///
/// * `snapshot` - the engine's latest snapshot.
/// * `kind` - one component, or `None` for every one.
/// * `today` - the day the marks are worked out for, "YYYY-MM-DD".
fn component_list_on(
    snapshot: &Snapshot,
    kind: Option<ComponentKind>,
    today: &str,
) -> ComponentList {
    let components = &snapshot.components;
    let mut list = Vec::new();
    for each in ComponentKind::ALL {
        if kind.is_some_and(|wanted| wanted != each) {
            continue;
        }
        let mut builds: Vec<&InstalledComponent> = components
            .installed
            .iter()
            .filter(|build| build.kind == each)
            .collect();
        builds.sort_by(|first, second| compare_versions(&second.version, &first.version));
        let installed: Vec<InstalledEntry> = builds
            .iter()
            .map(|build| {
                let mut used_by = build.used_by_projects.clone();
                used_by.extend(build.used_by_instances.iter().cloned());
                InstalledEntry {
                    version: build.version.clone(),
                    build: build.build.clone(),
                    folder: build.folder.clone(),
                    id: build.id.clone(),
                    usable: build.is_usable(),
                    problem: problem_of(build),
                    added_by_hand: build.added_by_hand,
                    end_of_life: end_of_life(snapshot, each, &build.version, today),
                    used_by,
                }
            })
            .collect();
        let downloadable: Vec<DownloadEntry> = components
            .releases(each)
            .into_iter()
            .filter(|release| {
                !builds
                    .iter()
                    .any(|build| build.is_usable() && build.version == release.version)
            })
            .map(|release| DownloadEntry {
                version: release.version.clone(),
                build: release.build.clone(),
                arch: release.arch.label().to_owned(),
                lts: release.lts,
                end_of_life: release.is_end_of_life(today),
                archived: release.is_archived(today),
                size_bytes: release.size,
                note: release.note.clone(),
            })
            .collect();
        if kind.is_none() && installed.is_empty() && downloadable.is_empty() {
            continue;
        }
        list.push(ComponentEntry {
            kind: kind_word(each).to_owned(),
            name: each.display_name().to_owned(),
            refreshed: REFRESHED_KINDS.contains(&each),
            installed,
            downloadable,
        });
    }
    ComponentList {
        components: list,
        checked_at: components.checked_at,
    }
}

/// Returns the next step after a source that could not be read.
///
/// * `kind` - the component.
/// * `offline` - the source could not be reached.
fn failure_next_step(kind: ComponentKind, offline: bool) -> String {
    let word = kind_word(kind);
    if offline {
        format!(
            "Check the internet connection and the HTTP proxy in PenDevo's Settings › Ports and network, \
             then run pendevo components refresh {word}."
        )
    } else {
        format!(
            "PenDevo keeps the {} versions of the last check. Try again later with pendevo \
             components refresh {word}; if it keeps failing, update PenDevo.",
            kind.display_name()
        )
    }
}

/// Turns a source's result into its line for the command.
///
/// * `source` - the source; `None` while it is being read.
pub fn source_line(source: &SourceCheck) -> Option<SourceLine> {
    let kind = source.kind;
    let line = |status: &str, millis: u64| SourceLine {
        kind: kind_word(kind).to_owned(),
        name: kind.display_name().to_owned(),
        status: status.to_owned(),
        millis,
        new_versions: Vec::new(),
        newest: None,
        error: None,
    };
    match &source.state {
        SourceState::Checking => None,
        SourceState::Done {
            new_versions,
            newest,
            millis,
        } => {
            let status = if new_versions.is_empty() {
                "up_to_date"
            } else {
                "new"
            };
            let mut done = line(status, *millis);
            done.new_versions.clone_from(new_versions);
            done.newest.clone_from(newest);
            Some(done)
        }
        SourceState::Failed {
            reason,
            offline,
            millis,
        } => {
            let mut done = line("failed", *millis);
            done.error = Some(SourceFailure {
                kind: if *offline { "offline" } else { "source_failed" }.to_owned(),
                message: format!("{reason} {}", failure_next_step(kind, *offline)),
            });
            Some(done)
        }
    }
}

/// Starts a check for new versions of some components, waits for its end and hands each
/// source to `on_source` as soon as it is read. A check that runs already (from the app) is
/// waited for first.
///
/// * `core` - the handle to the engine.
/// * `kinds` - the components; empty checks every one PenDevo refreshes.
/// * `deadline` - when the wait ends.
/// * `on_source` - called with each source that was read.
///
/// Returns every source, or why the check did not end.
fn run_check(
    core: &CoreHandle,
    kinds: &[ComponentKind],
    deadline: Instant,
    on_source: &mut dyn FnMut(&SourceLine),
) -> Result<CatalogCheck, Failure> {
    loop {
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if snapshot.components.check.running.is_empty() {
            break;
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(failed(
                "Another check for new versions is still running in PenDevo. Run the command \
                 again once it is done.",
            ));
        }
        std::thread::sleep(POLL);
    }
    let mark = core.snapshot().components.check.run;
    let started = Instant::now();
    core.send(Command::RefreshCatalog {
        kinds: kinds.to_vec(),
    });
    let mut run: Option<(u64, Vec<ComponentKind>)> = None;
    let mut lines: Vec<SourceLine> = Vec::new();
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        let check = &snapshot.components.check;
        if run.is_none() && check.run > mark {
            run = Some((check.run, check.running.clone()));
        }
        let Some((number, asked)) = &run else {
            if started.elapsed() >= START_WAIT {
                return Err(failed(
                    "PenDevo did not start the check for new versions. Run the command again.",
                ));
            }
            continue;
        };
        for source in &check.sources {
            if source.run != *number || !asked.contains(&source.kind) {
                continue;
            }
            if lines.iter().any(|line| line.kind == kind_word(source.kind)) {
                continue;
            }
            if let Some(line) = source_line(source) {
                on_source(&line);
                lines.push(line);
            }
        }
        if check.running.is_empty() || check.run != *number {
            if lines.len() < asked.len() {
                return Err(failed(
                    "The check for new versions was cancelled in PenDevo; nothing it found was \
                     saved.",
                ));
            }
            let new_versions = lines.iter().map(|line| line.new_versions.len()).sum();
            let failed_count = lines.iter().filter(|line| line.error.is_some()).count();
            return Ok(CatalogCheck {
                sources: lines,
                millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                new_versions,
                failed: failed_count,
            });
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "The check for new versions is still running after {} s; PenDevo goes on with \
                 it. Run pendevo components list in a moment, or give a longer --timeout.",
                started.elapsed().as_secs()
            )));
        }
    }
}

/// Returns a source's line as the command prints it: `Node.js   1.2 s   2 new: 24.24.0,
/// 22.22.1`.
///
/// * `line` - the source.
pub fn source_text(line: &SourceLine) -> String {
    let seconds = format!("{:.1} s", line.millis as f64 / 1000.0);
    let outcome = match (&line.error, line.new_versions.is_empty()) {
        (Some(error), _) => format!("failed: {}", error.message),
        (None, false) => format!(
            "{} new: {}",
            line.new_versions.len(),
            line.new_versions.join(", ")
        ),
        (None, true) => match &line.newest {
            Some(newest) => format!("up to date (newest {newest})"),
            None => "up to date".to_owned(),
        },
    };
    format!("{:<23} {seconds:>7}   {outcome}", line.name)
}

/// Checks for new versions of some components, or of all of them, and waits for the end
/// (`pendevo components refresh`). Each source goes to `progress` as soon as it is read.
///
/// * `core` - the handle to the engine.
/// * `kinds` - the components; empty checks every one.
/// * `timeout` - how long the check may take.
/// * `progress` - where the source lines go.
///
/// Returns every source, or why the check did not end.
pub(super) fn refresh_catalog(
    core: &CoreHandle,
    kinds: &[ComponentKind],
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<CatalogCheck, Failure> {
    for kind in kinds {
        if !REFRESHED_KINDS.contains(kind) {
            return Err(Failure::new(
                FailureKind::Refused,
                format!(
                    "{} versions come from PenDevo's built-in list, not from an official \
                     source; update PenDevo for newer ones. pendevo components refresh takes {}.",
                    kind.display_name(),
                    refreshed_words()
                ),
            ));
        }
    }
    let mut send = |line: &SourceLine| {
        progress(Progress {
            step: source_text(line),
            done_bytes: 0,
            total_bytes: None,
            source: Some(line.clone()),
        });
    };
    run_check(
        core,
        kinds,
        crate::command_pipe::deadline_after(timeout),
        &mut send,
    )
}

/// Returns the words of the components a check reads: `php, node, mariadb, ...`.
pub fn refreshed_words() -> String {
    let words: Vec<&str> = REFRESHED_KINDS
        .iter()
        .map(|kind| kind_word(*kind))
        .collect();
    words.join(", ")
}

/// Checks the sources of the versions PenDevo does not list yet, once, so a command that
/// names a brand-new version finds it (roadmap 22.8a).
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `versions` - the versions the command names, with their component.
/// * `timeout` - how long the check may take.
/// * `progress` - where progress lines go.
///
/// Returns the snapshot to plan with: a new one after a check, else the one given. Only
/// PenDevo closing is an error; a check that fails leaves the failure to the version's lookup.
pub(super) fn refresh_missing(
    core: &CoreHandle,
    snapshot: &Snapshot,
    versions: &[(ComponentKind, String)],
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<Snapshot, Failure> {
    let mut missing: Vec<(ComponentKind, String)> = Vec::new();
    for (kind, typed) in versions {
        if matches!(
            match_version(&snapshot.components, *kind, typed),
            VersionMatch::NotFound { .. }
        ) {
            missing.push((*kind, typed.clone()));
        }
    }
    check_sources(core, snapshot, &missing, timeout, progress)
}

/// Checks the sources of some components once, each named with the version PenDevo does not
/// list yet (roadmap 22.8a; 22.9 for the ranges a repo asks for). Components no refresh
/// reads are left out.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `missing` - each component with the version or range that nothing fits, as text.
/// * `timeout` - how long the check may take.
/// * `progress` - where progress lines go.
///
/// Returns a new snapshot after a check, else the one given. Only PenDevo closing is an
/// error; a check that fails leaves the failure to the version's lookup.
pub(super) fn check_sources(
    core: &CoreHandle,
    snapshot: &Snapshot,
    missing: &[(ComponentKind, String)],
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<Snapshot, Failure> {
    let mut kinds: Vec<ComponentKind> = Vec::new();
    for (kind, typed) in missing {
        if REFRESHED_KINDS.contains(kind) && !kinds.contains(kind) {
            progress(Progress {
                step: format!(
                    "{} {typed} is not in PenDevo's list; checking {} for new versions",
                    kind.display_name(),
                    source_site(*kind)
                ),
                done_bytes: 0,
                total_bytes: None,
                source: None,
            });
            kinds.push(*kind);
        }
    }
    if kinds.is_empty() {
        return Ok(snapshot.clone());
    }
    match run_check(
        core,
        &kinds,
        crate::command_pipe::deadline_after(timeout),
        &mut |_| {},
    ) {
        Err(failure) if failure.kind == FailureKind::Closing => return Err(failure),
        _ => {}
    }
    Ok((*core.snapshot()).clone())
}

/// Makes the failure of a version PenDevo has neither installed nor in its catalog. It tells
/// apart a source that does not offer it, one that answered with an error and one that could
/// not be reached, from the latest check of that component, and lists the next steps in the
/// order an AI tool should try them.
///
/// * `snapshot` - the components, folders and the latest check.
/// * `kind` - the component.
/// * `typed` - what the user typed.
/// * `nearest` - the nearest versions PenDevo has.
pub fn missing_version(
    snapshot: &Snapshot,
    kind: ComponentKind,
    typed: &str,
    nearest: &[String],
) -> Failure {
    let name = kind.display_name();
    let word = kind_word(kind);
    let site = source_site(kind);
    let installed = snapshot.components.installed_versions(kind);
    let state = snapshot
        .components
        .check
        .source(kind)
        .map(|source| &source.state);
    let (failure_kind, why) = match state {
        _ if !REFRESHED_KINDS.contains(&kind) => (
            FailureKind::NotFound,
            format!("{name} versions come from PenDevo's built-in list."),
        ),
        Some(SourceState::Failed {
            reason,
            offline: true,
            ..
        }) => (
            FailureKind::Offline,
            format!("PenDevo could not reach {site} to check for new {name} versions: {reason}"),
        ),
        Some(SourceState::Failed { reason, .. }) => (
            FailureKind::SourceFailed,
            format!("Checking {site} for new {name} versions failed: {reason}"),
        ),
        _ => (
            FailureKind::NotFound,
            format!("{site} was checked and offers no {name} {typed} that PenDevo can install."),
        ),
    };
    let listed: Vec<String> = nearest
        .iter()
        .map(|version| {
            if installed.contains(version) {
                format!("{version} (installed)")
            } else {
                version.clone()
            }
        })
        .collect();
    let nearest_text = if listed.is_empty() {
        format!("PenDevo has no {name} build at all.")
    } else {
        format!("The nearest PenDevo has: {}.", listed.join(", "))
    };
    let use_installed = if installed.is_empty() {
        format!(
            "(1) no {name} build is installed, so there is none to use instead (pendevo \
             components list {word} --json shows every version)"
        )
    } else {
        format!(
            "(1) use an installed {name} build that fits ({}; pendevo components list {word} \
             --json shows every version)",
            installed.join(", ")
        )
    };
    let first = match failure_kind {
        FailureKind::Offline => "Check the internet connection and the HTTP proxy in \
                                  Settings › Ports and network, then run the command again. Meanwhile: "
            .to_owned(),
        FailureKind::SourceFailed => {
            format!("Try again later (pendevo components refresh {word}). Meanwhile: ")
        }
        _ => String::new(),
    };
    let bin = snapshot.folders.data.join("bin").join(kind.folder_name());
    let message = format!(
        "{name} {typed} is not installed and not in PenDevo's list. {why} {nearest_text} \
         What to do, in this order: {first}{use_installed}; (2) run pendevo update --check: \
         newer PenDevo releases bring new builds to download (ask the user before pendevo \
         update --yes); (3) only after asking the user, add the build by hand: unpack the \
         official Windows build of {name} {typed} into a folder of its own in {}, then run \
         pendevo components rescan.",
        bin.display()
    );
    Failure::new(failure_kind, message)
}

/// Installs a version as Install component does and waits until its build can be used
/// (`pendevo components install`). A version PenDevo does not list makes it check the
/// component's source once first.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `kind` - the component.
/// * `typed` - the version, or a version line (`24`).
/// * `timeout` - how long the check and the download may take.
/// * `progress` - where progress lines go.
///
/// Returns the build, or why it was not installed.
pub(super) fn install_component(
    core: &CoreHandle,
    snapshot: &Snapshot,
    kind: ComponentKind,
    typed: &str,
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<InstalledBuild, Failure> {
    let deadline = crate::command_pipe::deadline_after(timeout);
    let versions = [(kind, typed.to_owned())];
    let snapshot = refresh_missing(core, snapshot, &versions, timeout, progress)?;
    let name = kind.display_name();
    let built = |version: &str, id: String, already: bool, message: String| InstalledBuild {
        kind: kind_word(kind).to_owned(),
        name: name.to_owned(),
        version: version.to_owned(),
        folder: core
            .snapshot()
            .components
            .usable_builds(kind)
            .into_iter()
            .find(|build| build.id.as_deref() == Some(id.as_str()))
            .map(|build| build.folder.clone()),
        id,
        already_installed: already,
        message,
    };
    match match_version(&snapshot.components, kind, typed) {
        VersionMatch::Installed { pin, version } => {
            let typed_clean = typed.trim().trim_start_matches(['v', 'V']);
            let newer = snapshot
                .components
                .releases(kind)
                .into_iter()
                .filter(|release| !release.is_archived(&lifecycle::today()))
                .find(|release| version_matches(&release.version, typed_clean))
                .filter(|release| {
                    compare_versions(&release.version, &version) == std::cmp::Ordering::Greater
                })
                .map(|release| release.version.clone());
            let mut message = format!("{name} {version} is installed already.");
            if let Some(newer) = newer {
                message.push_str(&format!(
                    " {name} {newer} can be downloaded: pendevo components install {} {newer}.",
                    kind_word(kind)
                ));
            }
            Ok(built(&version, pin, true, message))
        }
        VersionMatch::Download(release) => {
            let proxy_was_missing = snapshot.proxy.version.is_none();
            let id = install_release(core, &release, deadline, progress)?;
            let mut message = format!("{name} {} is installed.", release.version);
            // The first Nginx is the Web proxy's: it starts on it, as after Install the Web
            // proxy in the app (roadmap 42.9).
            if kind == ComponentKind::Nginx && proxy_was_missing {
                message.push(' ');
                message.push_str(&start_proxy_after_install(core, deadline));
            }
            // PHP brings the CA bundle along when there is none, as the ticked box in
            // Install component does (roadmap 42.9), so HTTPS calls from PHP work.
            if kind == ComponentKind::Php
                && let Some(bundle) = missing_ca_bundle(&core.snapshot())
            {
                match install_release(core, &bundle, deadline, progress) {
                    Ok(_) => message.push_str(&format!(
                        " The CA bundle {} came with it, for HTTPS calls from PHP.",
                        bundle.version
                    )),
                    Err(failure) => message.push_str(&format!(
                        " The CA bundle was not installed: {} Install it with `pendevo \
                         components install cacert {}`.",
                        failure.message, bundle.version
                    )),
                }
            }
            Ok(built(&release.version, id, false, message))
        }
        VersionMatch::NotFound { nearest } => {
            Err(missing_version(&snapshot, kind, typed, &nearest))
        }
    }
}

/// Returns the command that installs a component's newest version, for messages that say
/// "install it on the Components page" (roadmap 42.9).
///
/// * `snapshot` - the catalog.
/// * `kind` - the component.
pub(crate) fn install_command(snapshot: &Snapshot, kind: ComponentKind) -> String {
    match snapshot.components.releases(kind).first() {
        Some(release) => format!(
            "pendevo components install {} {}",
            kind_word(kind),
            release.version
        ),
        None => format!("pendevo components list {}", kind_word(kind)),
    }
}

/// Starts the Web proxy on the Nginx just installed and waits until it runs.
///
/// * `core` - the handle to the engine.
/// * `deadline` - when the wait ends.
///
/// Returns what happened, for the command's message.
fn start_proxy_after_install(core: &CoreHandle, deadline: std::time::Instant) -> String {
    use crate::command_pipe::answers::service_status_word;
    core.send(crate::api::Command::StartProxy);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let snapshot = core.snapshot();
        match service_status_word(&snapshot.proxy) {
            "running" => return "The Web proxy runs on it.".to_owned(),
            "crashed" => {
                return "The Web proxy did not start on it: run `pendevo logs proxy` to see \
                        why, then `pendevo start proxy`."
                    .to_owned();
            }
            _ => {}
        }
        if crate::command_pipe::time_is_up(deadline) {
            return "The Web proxy is still starting on it; `pendevo list` shows when it runs."
                .to_owned();
        }
    }
}

/// Returns the newest CA bundle of the catalog when none is installed, as Install component
/// offers it with PHP.
///
/// * `snapshot` - the installed builds and the catalog.
fn missing_ca_bundle(snapshot: &Snapshot) -> Option<crate::catalog::Release> {
    let components = &snapshot.components;
    if components
        .installed
        .iter()
        .any(|component| component.kind == ComponentKind::CaBundle)
    {
        return None;
    }
    components
        .releases(ComponentKind::CaBundle)
        .first()
        .map(|release| (*release).clone())
}

/// Scans `<data>\bin` again as Rescan does, and waits for the end
/// (`pendevo components rescan`).
///
/// * `core` - the handle to the engine.
/// * `timeout` - how long the scan may take.
///
/// Returns what the scan found, or why it did not end.
pub(super) fn rescan(core: &CoreHandle, timeout: Duration) -> Result<RescanOutcome, Failure> {
    let mark = core.snapshot().components.scans;
    core.send(Command::RescanComponents);
    let deadline = crate::command_pipe::deadline_after(timeout.max(START_WAIT));
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if snapshot.components.scans > mark {
            let mut builds = Vec::new();
            let mut attention = Vec::new();
            for build in &snapshot.components.installed {
                match problem_of(build) {
                    None => builds.push(format!("{} {}", build.kind.display_name(), build.version)),
                    Some(problem) => {
                        attention.push(format!("{}: {problem}", build.folder.display()))
                    }
                }
            }
            let message = rescan_message(builds.len(), attention.len());
            return Ok(RescanOutcome {
                builds,
                attention,
                message,
            });
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(
                "The scan of bin is still running; PenDevo goes on with it. Run pendevo \
                 components list in a moment.",
            ));
        }
    }
}

/// Returns the result line of `pendevo components rescan`, with "build" and "folder" in the
/// singular for one.
///
/// * `usable` - the builds that can be used.
/// * `attention` - the folders that need attention.
fn rescan_message(usable: usize, attention: usize) -> String {
    let builds = if usable == 1 { "build" } else { "builds" };
    if attention == 0 {
        return format!("Scanned bin: {usable} usable {builds}.");
    }
    let folders = if attention == 1 {
        "folder needs"
    } else {
        "folders need"
    };
    format!("Scanned bin: {usable} usable {builds}, {attention} {folders} attention.")
}

/// Reads an extension name as typed: `intl`, `php_intl.dll`, `ext-intl`.
///
/// * `typed` - what was typed.
fn extension_name(typed: &str) -> String {
    let name = typed.trim().to_lowercase();
    let name = name.strip_prefix("ext-").unwrap_or(&name);
    let name = name.strip_prefix("php_").unwrap_or(name);
    name.strip_suffix(".dll").unwrap_or(name).to_owned()
}

/// Lists a project's PHP extensions, or turns one on or off and saves the project as the PHP
/// tab does (`pendevo ext`). A PECL extension PenDevo offers for the build is downloaded
/// into it first. A running project restarts with the change.
///
/// * `core` - the handle to the engine.
/// * `snapshot` - the snapshot the request was read against.
/// * `project` - the project.
/// * `change` - the change; `None` lists.
/// * `timeout` - how long a download and the restart may take.
/// * `progress` - where progress lines go.
///
/// Returns the extensions after the change, or why nothing was changed.
pub(super) fn php_extensions(
    core: &CoreHandle,
    snapshot: &Snapshot,
    project: &str,
    change: Option<&ExtensionChange>,
    timeout: Duration,
    progress: &mut dyn FnMut(Progress),
) -> Result<ExtensionList, Failure> {
    let deadline = crate::command_pipe::deadline_after(timeout);
    let view = find_project(snapshot, project)?;
    let name = view.name().to_owned();
    let Runtime::Php(php) = &view.project.runtime else {
        return Err(Failure::new(
            FailureKind::Refused,
            format!("{name} runs on Node.js or Bun and has no PHP extensions."),
        ));
    };
    let pin = php.php.clone();
    let build_of = |snapshot: &Snapshot| {
        snapshot
            .components
            .build(ComponentKind::Php, &pin)
            .filter(|build| build.is_usable())
            .cloned()
    };
    let Some(mut build) = build_of(snapshot) else {
        return Err(failed(format!(
            "The PHP build of {name} is not installed. Run pendevo config {name} --php \
             <version> to give it one (pendevo components list php shows them)."
        )));
    };
    let Some(change) = change else {
        return Ok(extension_list(&view.project, &build, None, None));
    };
    let wanted = extension_name(&change.name);
    let in_build = build
        .php_extensions
        .iter()
        .any(|extension| extension.name == wanted);
    if !in_build && change.on {
        let Some(offer) = build
            .pecl_offers
            .iter()
            .find(|offer| offer.name == wanted)
            .cloned()
        else {
            let names: Vec<&str> = build
                .php_extensions
                .iter()
                .map(|extension| extension.name.as_str())
                .collect();
            return Err(Failure::new(
                FailureKind::NotFound,
                format!(
                    "PHP {} has no extension {wanted}, and PenDevo has no PECL build of it for \
                     this PHP. Its extensions: {}. Run pendevo ext list to see them.",
                    build.version,
                    names.join(", ")
                ),
            ));
        };
        build = install_pecl(
            core,
            &build,
            &offer.name,
            &offer.version,
            deadline,
            progress,
        )?;
    }
    let mut changed = view.project.clone();
    let default_on = build
        .php_extensions
        .iter()
        .find(|extension| extension.name == wanted)
        .map(|extension| extension.on_by_default);
    let now_on = changed
        .php
        .extensions
        .get(&wanted)
        .copied()
        .or(default_on)
        .unwrap_or(false);
    let word = if change.on { "on" } else { "off" };
    if now_on == change.on
        && (default_on.is_some() || !changed.php.extensions.contains_key(&wanted))
    {
        let message = format!("{wanted} is {word} already for {name}.");
        return Ok(extension_list(&changed, &build, None, Some(message)));
    }
    match default_on {
        Some(default) if default == change.on => {
            changed.php.extensions.remove(&wanted);
        }
        Some(_) => {
            changed.php.extensions.insert(wanted.clone(), change.on);
        }
        // Turned on before but not in this build: turning it off removes it.
        None => {
            changed.php.extensions.remove(&wanted);
        }
    }
    let was_up = matches!(
        view.status,
        ProjectStatus::Running | ProjectStatus::Starting
    );
    let message = save_project(core, changed, &view.project, was_up, deadline, timeout)?;
    let snapshot = core.snapshot();
    let view = find_project(&snapshot, &name)?;
    let build = build_of(&snapshot).unwrap_or(build);
    Ok(extension_list(
        &view.project,
        &build,
        Some(format!("{wanted} {word}")),
        Some(message),
    ))
}

/// Downloads a PECL extension into a PHP build as Install on the PHP tab does, and waits
/// until the build lists it.
///
/// * `core` - the handle to the engine.
/// * `build` - the PHP build.
/// * `extension` - the extension.
/// * `version` - its version, for the progress lines.
/// * `deadline` - when the wait ends.
/// * `progress` - where progress lines go.
///
/// Returns the build as it is after the download, or why it failed.
fn install_pecl(
    core: &CoreHandle,
    build: &InstalledComponent,
    extension: &str,
    version: &str,
    deadline: Instant,
    progress: &mut dyn FnMut(Progress),
) -> Result<InstalledComponent, Failure> {
    let Some(id) = build.id.clone() else {
        return Err(failed(
            "The PHP build has no id; run pendevo components rescan.",
        ));
    };
    let task_mark = core
        .snapshot()
        .tasks
        .iter()
        .map(|task| task.id)
        .max()
        .unwrap_or(0);
    core.send(Command::InstallPeclExtension {
        php: id.clone(),
        extension: extension.to_owned(),
    });
    progress(Progress {
        step: format!(
            "Downloading {extension} {version} into PHP {}",
            build.version
        ),
        done_bytes: 0,
        total_bytes: None,
        source: None,
    });
    let has_it = |snapshot: &Snapshot| {
        snapshot
            .components
            .build(ComponentKind::Php, &id)
            .filter(|found| {
                found
                    .php_extensions
                    .iter()
                    .any(|known| known.name == extension)
            })
            .cloned()
    };
    loop {
        std::thread::sleep(POLL);
        let snapshot = core.snapshot();
        if snapshot.closing.is_some() {
            return Err(closing_failure());
        }
        if let Some(found) = has_it(&snapshot) {
            return Ok(found);
        }
        let task = snapshot.tasks.iter().find(|task| {
            task.id > task_mark
                && matches!(&task.kind, TaskKind::PeclExtension { php, extension: name }
                    if *php == id && name == extension)
        });
        match task.map(|task| &task.state) {
            Some(TaskState::Failed { message }) => {
                return Err(failed(format!(
                    "{extension} could not be added to PHP {}: {message}",
                    build.version
                )));
            }
            Some(TaskState::Cancelled) => {
                return Err(failed(format!(
                    "The download of {extension} was cancelled in PenDevo."
                )));
            }
            _ => {}
        }
        if crate::command_pipe::time_is_up(deadline) {
            return Err(still_running(format!(
                "The download of {extension} is still running; PenDevo goes on with it. Run \
                 the command again once it is done."
            )));
        }
    }
}

/// Builds the answer of `pendevo ext`.
///
/// * `project` - the project.
/// * `build` - its PHP build.
/// * `changed` - what was turned on or off.
/// * `message` - what was done.
fn extension_list(
    project: &crate::project::Project,
    build: &InstalledComponent,
    changed: Option<String>,
    message: Option<String>,
) -> ExtensionList {
    let extensions = build
        .php_extensions
        .iter()
        .map(|extension| ExtensionEntry {
            name: extension.name.clone(),
            on: project
                .php
                .extensions
                .get(&extension.name)
                .copied()
                .unwrap_or(extension.on_by_default),
            on_by_default: extension.on_by_default,
            pecl: extension.pecl,
        })
        .collect();
    let pecl_offers = build
        .pecl_offers
        .iter()
        .map(|offer| PeclEntry {
            name: offer.name.clone(),
            version: offer.version.clone(),
            description: offer.description.clone(),
            size_bytes: offer.size_bytes,
        })
        .collect();
    ExtensionList {
        project: project.name.to_string(),
        php: build.version.clone(),
        extensions,
        pecl_offers,
        changed,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::VersionCheck;

    #[test]
    fn the_rescan_line_counts_in_the_singular_and_plural() {
        assert_eq!(rescan_message(20, 0), "Scanned bin: 20 usable builds.");
        assert_eq!(
            rescan_message(20, 1),
            "Scanned bin: 20 usable builds, 1 folder needs attention."
        );
        assert_eq!(
            rescan_message(1, 2),
            "Scanned bin: 1 usable build, 2 folders need attention."
        );
    }

    fn snapshot_with(kind: ComponentKind, state: Option<SourceState>) -> Snapshot {
        let mut snapshot = Snapshot::default();
        if let Some(state) = state {
            snapshot.components.check = VersionCheck {
                run: 1,
                running: Vec::new(),
                sources: vec![SourceCheck {
                    kind,
                    run: 1,
                    state,
                }],
            };
        }
        snapshot
    }

    #[test]
    fn a_missing_version_says_whether_the_source_was_read() {
        let nearest = vec!["24.11.1".to_owned()];
        let checked = snapshot_with(
            ComponentKind::Node,
            Some(SourceState::Done {
                new_versions: Vec::new(),
                newest: Some("25.2.1".to_owned()),
                millis: 900,
            }),
        );
        let failure = missing_version(&checked, ComponentKind::Node, "99", &nearest);
        assert_eq!(failure.kind, FailureKind::NotFound);
        assert!(
            failure.message.contains("nodejs.org was checked"),
            "{}",
            failure.message
        );
        assert!(failure.message.contains("24.11.1"), "{}", failure.message);
        let first = failure.message.find("(1)").unwrap();
        let second = failure
            .message
            .find("(2) run pendevo update --check")
            .unwrap();
        let third = failure.message.find("(3) only after asking").unwrap();
        assert!(first < second && second < third, "{}", failure.message);
        assert!(
            failure.message.contains("pendevo components rescan"),
            "{}",
            failure.message
        );
        assert!(
            failure
                .message
                .contains("ask the user before pendevo update --yes"),
            "{}",
            failure.message
        );
        assert!(
            failure
                .message
                .contains("(1) no Node.js build is installed"),
            "{}",
            failure.message
        );

        let offline = snapshot_with(
            ComponentKind::Node,
            Some(SourceState::Failed {
                reason: "Cannot download https://nodejs.org/dist/index.json".to_owned(),
                offline: true,
                millis: 30_000,
            }),
        );
        let failure = missing_version(&offline, ComponentKind::Node, "99", &nearest);
        assert_eq!(failure.kind, FailureKind::Offline);
        assert!(
            failure.message.contains("internet connection"),
            "{}",
            failure.message
        );

        let broken = snapshot_with(
            ComponentKind::Node,
            Some(SourceState::Failed {
                reason: "The list has no versions".to_owned(),
                offline: false,
                millis: 300,
            }),
        );
        let failure = missing_version(&broken, ComponentKind::Node, "99", &nearest);
        assert_eq!(failure.kind, FailureKind::SourceFailed);
        assert!(
            failure.message.contains("pendevo components refresh node"),
            "{}",
            failure.message
        );

        // Nginx versions come with PenDevo; there is no source to read.
        let failure = missing_version(&Snapshot::default(), ComponentKind::Nginx, "9.9", &[]);
        assert_eq!(failure.kind, FailureKind::NotFound);
        assert!(
            failure.message.contains("built-in list"),
            "{}",
            failure.message
        );
    }

    #[test]
    fn a_missing_version_names_the_installed_builds_first() {
        let mut snapshot = snapshot_with(ComponentKind::Node, None);
        for version in ["22.21.1", "24.11.1"] {
            snapshot.components.installed.push(InstalledComponent {
                kind: ComponentKind::Node,
                id: Some(format!("node-{version}")),
                folder_name: format!("node-{version}"),
                folder: std::path::PathBuf::from(format!("node-{version}")),
                version: version.to_owned(),
                build: "x64".to_owned(),
                added_by_hand: false,
                health: Health::Ready,
                folder_name_says: None,
                xdebug: None,
                php_extensions: Vec::new(),
                pecl_offers: Vec::new(),
                corepack: false,
                size_bytes: 0,
                used_by_projects: Vec::new(),
                used_by_instances: Vec::new(),
                used_by_proxy: false,
                used_by_adminer: false,
                on_terminal_path: false,
            });
        }
        let nearest = vec!["24.11.1".to_owned()];
        let failure = missing_version(&snapshot, ComponentKind::Node, "99", &nearest);
        let message = &failure.message;
        assert!(message.contains("24.11.1 (installed)"), "{message}");
        let first = message
            .find("(1) use an installed Node.js build that fits (24.11.1, 22.21.1;")
            .expect(message);
        let second = message
            .find("(2) run pendevo update --check")
            .expect(message);
        let third = message
            .find("(3) only after asking the user, add the build by hand")
            .expect(message);
        let rescan = message.find("pendevo components rescan").expect(message);
        assert!(
            first < second && second < third && third < rescan,
            "{message}"
        );
    }

    #[test]
    fn a_source_line_gives_the_time_and_the_outcome() {
        let line = |state: SourceState| {
            source_line(&SourceCheck {
                kind: ComponentKind::Node,
                run: 1,
                state,
            })
            .unwrap()
        };
        let new = line(SourceState::Done {
            new_versions: vec!["24.24.0".to_owned(), "22.22.1".to_owned()],
            newest: Some("24.24.0".to_owned()),
            millis: 1_240,
        });
        assert_eq!(new.status, "new");
        assert!(
            source_text(&new).ends_with("1.2 s   2 new: 24.24.0, 22.22.1"),
            "{}",
            source_text(&new)
        );
        let same = line(SourceState::Done {
            new_versions: Vec::new(),
            newest: Some("25.2.1".to_owned()),
            millis: 800,
        });
        assert_eq!(same.status, "up_to_date");
        assert!(
            source_text(&same).contains("up to date (newest 25.2.1)"),
            "{}",
            source_text(&same)
        );
        let failed = line(SourceState::Failed {
            reason: "no route".to_owned(),
            offline: true,
            millis: 100,
        });
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.error.as_ref().unwrap().kind, "offline");
        assert!(
            source_text(&failed).contains("failed: no route"),
            "{}",
            source_text(&failed)
        );
        assert!(
            source_line(&SourceCheck {
                kind: ComponentKind::Node,
                run: 1,
                state: SourceState::Checking,
            })
            .is_none()
        );
    }

    /// The list marks PHP 8.2 end of life once the clock passes its last day, with no new
    /// check; the JSON keeps the fields `pendevo components list --json` always had.
    #[test]
    fn the_list_marks_end_of_life_by_the_clock_and_keeps_its_json_shape() {
        let catalog = crate::catalog::Catalog::built_in().unwrap();
        let php82 = catalog
            .releases(ComponentKind::Php)
            .into_iter()
            .find(|release| release.version.starts_with("8.2."))
            .unwrap()
            .clone();
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![php82];
        let marks = |today: &str| {
            let list = component_list_on(&snapshot, Some(ComponentKind::Php), today);
            list.components[0].downloadable[0].end_of_life
        };
        assert!(!marks("2026-12-31"));
        assert!(marks("2027-01-01"));

        let list = component_list_on(&snapshot, Some(ComponentKind::Php), "2027-01-01");
        let json = serde_json::to_value(&list).unwrap();
        let download = &json["components"][0]["downloadable"][0];
        let mut keys: Vec<&str> = download
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "arch",
                "archived",
                "build",
                "end_of_life",
                "lts",
                "note",
                "size_bytes",
                "version"
            ]
        );
        assert_eq!(download["end_of_life"], serde_json::Value::Bool(true));
    }
}
