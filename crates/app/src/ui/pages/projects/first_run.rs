// 1.1h: Projects · first run, Install the basics.

//! The first-run box on the Projects screen (spec: MVP features → First run; design updates
//! U). It offers PHP, Node.js and MySQL with nothing ticked, downloads the ticked ones and
//! shows the progress of each row. Nginx is installed before it, by Install the Web proxy
//! (0.1). It never comes back once anything else is installed.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{Command, CoreHandle, Snapshot, Task, TaskKind, TaskState};
use pendevo_core::catalog::{ComponentKind, Release};
use pendevo_core::databases::instance::Engine;

use crate::app::{Page, UiState};
use crate::ui::format::megabytes;
use crate::ui::pages::projects::ProjectsState;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};
use crate::ui::widgets::empty_state;

/// The port of the MySQL instance created after the first-run download.
const FIRST_MYSQL_PORT: u16 = 3307;

/// One row of Install the basics.
#[derive(Debug, Clone, PartialEq)]
pub struct Basic {
    pub release: Release,
    pub purpose: &'static str,
}

/// Returns the components the box offers: the newest supported PHP NTS x64, the newest
/// Node.js LTS and the newest MySQL 8.4. A component missing from the catalog is left out.
///
/// * `snapshot` - the core's snapshot with the catalog.
pub fn basics(snapshot: &Snapshot) -> Vec<Basic> {
    let components = &snapshot.components;
    let mut list = Vec::new();
    let today = crate::ui::format::today();
    let php = components
        .releases(ComponentKind::Php)
        .into_iter()
        .find(|release| {
            !release.is_end_of_life(&today)
                && release.build.contains("NTS")
                && release.build.contains("x64")
        });
    if let Some(release) = php {
        list.push(Basic {
            release: release.clone(),
            purpose: "For PHP projects, with Composer",
        });
    }
    let node = components
        .releases(ComponentKind::Node)
        .into_iter()
        .find(|release| release.lts);
    if let Some(release) = node {
        // Corepack ships only with some Node.js versions.
        let purpose = if pendevo_core::node::release_has_corepack(&release.version) {
            "For Node projects, with npm and corepack"
        } else {
            "For Node projects, with npm"
        };
        list.push(Basic {
            release: release.clone(),
            purpose,
        });
    }
    let mysql = components
        .releases(ComponentKind::Mysql)
        .into_iter()
        .find(|release| release.version.starts_with("8.4."));
    if let Some(release) = mysql {
        list.push(Basic {
            release: release.clone(),
            purpose: "One instance on :3307, created after the download",
        });
    }
    list
}

/// Returns whether the Projects screen shows the first-run box: no projects and nothing
/// installed but the Web proxy's Nginx and the CA bundle, or a download still in progress.
///
/// * `snapshot` - the core's snapshot.
pub fn should_show(snapshot: &Snapshot) -> bool {
    if !snapshot.projects.is_empty() {
        return false;
    }
    let downloading = snapshot.tasks.iter().any(|task| {
        matches!(task.kind, TaskKind::Install { .. }) && task.state == TaskState::Running
    });
    let only_basics_of_pendevo = snapshot.components.installed.iter().all(|component| {
        component.kind == ComponentKind::Nginx || component.kind == ComponentKind::CaBundle
    });
    only_basics_of_pendevo || downloading
}

/// Returns whether the Projects screen shows the first-run box: when [`should_show`] says so,
/// or while a row whose download was cancelled or failed in this session waits for Retry or
/// Dismiss. A download that ends while the box is shown is remembered here, so the box does not
/// vanish with the last running row.
///
/// * `projects` - the Projects screen state with the remembered rows.
/// * `snapshot` - the core's snapshot.
pub fn visible(projects: &mut ProjectsState, snapshot: &Snapshot) -> bool {
    // Once a project exists, the rows kept for Retry are no longer relevant.
    if !snapshot.projects.is_empty() {
        projects.basics_unfinished.clear();
    }
    let rows = basics(snapshot);
    for row in &rows {
        let kind = row.release.kind;
        // An installed component is neither ticked nor kept for Retry.
        if kind_installed(snapshot, kind) {
            projects
                .basics_unfinished
                .retain(|(known, _)| *known != kind);
            projects.basics_ticked.retain(|known| *known != kind);
            continue;
        }
        // A dismissed download keeps the box no more, even while its task is still shown.
        let task = task_of(snapshot, &row.release)
            .filter(|task| !projects.basics_dismissed.contains(&task.id));
        let ended = match task.map(|task| &task.state) {
            Some(TaskState::Cancelled) => Some(true),
            Some(TaskState::Failed { .. }) => Some(false),
            Some(TaskState::Running | TaskState::Done) => {
                projects
                    .basics_unfinished
                    .retain(|(known, _)| *known != kind);
                None
            }
            None => None,
        };
        if let Some(cancelled) = ended
            && projects.basics_shown
            && snapshot.projects.is_empty()
        {
            projects
                .basics_unfinished
                .retain(|(known, _)| *known != kind);
            projects.basics_unfinished.push((kind, cancelled));
        }
    }
    let kept = snapshot.projects.is_empty() && !projects.basics_unfinished.is_empty();
    let shown = should_show(snapshot) || kept;
    projects.basics_shown = shown;
    shown
}

/// Draws the hatched empty state with the Install the basics box.
///
/// * `ui` - the area under the Services strip.
/// * `state` - the UI state.
/// * `snapshot` - the core's snapshot.
/// * `core` - for sending commands.
pub fn show(ui: &mut Ui, state: &mut UiState, snapshot: &Snapshot, core: &CoreHandle) {
    let size = Vec2::new(ui.available_width(), ui.available_height());
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut clicks = Clicks::default();
    let rows = basics(snapshot);
    empty_state::show(ui, rect, |ui| {
        pen::card(Margin::symmetric(22, 18)).show(ui, |ui| {
            ui.set_width(476.0);
            box_contents(ui, state, snapshot, core, &rows, &mut clicks);
        });
    });
    if clicks.choose_versions {
        state.navigate(Page::Components);
    }
    if clicks.dismiss {
        dismiss(&mut state.projects, snapshot, &rows);
    }
    if clicks.install {
        for row in installable_ticked(&state.projects, snapshot, &rows) {
            send_install(core, &row.release);
        }
    }
}

/// Returns whether a build of a component is installed.
///
/// * `snapshot` - the installed builds.
/// * `kind` - the component.
fn kind_installed(snapshot: &Snapshot, kind: ComponentKind) -> bool {
    snapshot
        .components
        .installed
        .iter()
        .any(|component| component.kind == kind)
}

/// Returns the ticked rows that Install sends: an installed component is never installed
/// again.
///
/// * `projects` - the ticked components.
/// * `snapshot` - the installed builds.
/// * `rows` - the box's rows.
fn installable_ticked<'a>(
    projects: &ProjectsState,
    snapshot: &Snapshot,
    rows: &'a [Basic],
) -> Vec<&'a Basic> {
    rows.iter()
        .filter(|row| {
            projects.basics_ticked.contains(&row.release.kind)
                && !kind_installed(snapshot, row.release.kind)
        })
        .collect()
}

/// Dismiss: the cancelled and failed rows no longer keep the box, also while their task is
/// still in the snapshot.
///
/// * `projects` - the remembered rows.
/// * `snapshot` - the tasks.
/// * `rows` - the box's rows.
fn dismiss(projects: &mut ProjectsState, snapshot: &Snapshot, rows: &[Basic]) {
    projects.basics_unfinished.clear();
    for row in rows {
        if let Some(task) = task_of(snapshot, &row.release)
            && matches!(task.state, TaskState::Cancelled | TaskState::Failed { .. })
            && !projects.basics_dismissed.contains(&task.id)
        {
            projects.basics_dismissed.push(task.id);
        }
    }
}

/// The buttons of the box's footer that were clicked.
#[derive(Debug, Default)]
struct Clicks {
    install: bool,
    choose_versions: bool,
    dismiss: bool,
}

/// The title, the rows and the footer of the box.
fn box_contents(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    rows: &[Basic],
    clicks: &mut Clicks,
) {
    let theme = theme();
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        pen::text(ui, "Install the basics", theme.bold(20.0), theme.ink);
        ui.add_space(2.0);
        let mut intro = egui::text::LayoutJob::default();
        let muted = egui::TextFormat::simple(theme.body(12.0), theme.muted);
        let mono = egui::TextFormat::simple(theme.mono(12.0), theme.ink2);
        intro.append(
            "PenDevo downloads these from their official sites into ",
            0.0,
            muted.clone(),
        );
        intro.append("<data>\\bin", 0.0, mono);
        intro.append(
            ". Tick what you need; everything else is in Components.",
            0.0,
            muted,
        );
        intro.wrap.max_width = ui.available_width();
        ui.label(intro);
        ui.add_space(10.0);

        let mut total_bytes = 0;
        let mut count = 0;
        for row in rows {
            let task = task_of(snapshot, &row.release);
            // A download that ended and has left the tasks keeps its Cancelled or Failed row.
            let ended = state
                .projects
                .basics_unfinished
                .iter()
                .find(|(kind, _)| *kind == row.release.kind)
                .map(|(_, cancelled)| *cancelled);
            let installed = kind_installed(snapshot, row.release.kind);
            let mut ticked = !installed && state.projects.basics_ticked.contains(&row.release.kind);
            let shown = RowState {
                task,
                ended,
                installed,
            };
            if basic_row(ui, row, &mut ticked, shown, &mut state.cancelling, core) {
                if ticked {
                    state.projects.basics_ticked.push(row.release.kind);
                } else {
                    state
                        .projects
                        .basics_ticked
                        .retain(|kind| *kind != row.release.kind);
                }
            }
            if ticked {
                count += 1;
                total_bytes += row.release.size.unwrap_or(0);
            }
        }

        // Downloads started elsewhere (the CA bundle that Install component adds to PHP)
        // grey the Install button out too, so they are shown here with their own Cancel.
        for task in other_downloads(snapshot, rows) {
            other_download_row(ui, task, &mut state.cancelling, core);
        }

        divider(ui);
        ui.add_space(12.0);
        let busy = snapshot.tasks.iter().any(|task| {
            matches!(task.kind, TaskKind::Install { .. }) && task.state == TaskState::Running
        });
        let (footer, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
        let summary = if count == 0 {
            "Nothing ticked yet".to_owned()
        } else {
            format!(
                "{} · about {}",
                crate::ui::format::plural(u64::try_from(count).unwrap_or(0), "component"),
                megabytes(total_bytes)
            )
        };
        ui.painter().text(
            Pos2::new(footer.left(), footer.center().y),
            Align2::LEFT_CENTER,
            summary,
            theme.body(12.0),
            theme.muted,
        );
        let mut buttons = ui.new_child(
            UiBuilder::new()
                .max_rect(footer)
                .layout(Layout::right_to_left(Align::Center)),
        );
        buttons.spacing_mut().item_spacing.x = 10.0;
        let label = format!(
            "Install {}",
            crate::ui::format::plural(u64::try_from(count).unwrap_or(0), "component")
        );
        if count > 0
            && buttons
                .add(PenButton::primary(label).enabled(!busy))
                .clicked()
        {
            clicks.install = true;
        }
        if buttons.add(PenButton::new("Choose versions…")).clicked() {
            clicks.choose_versions = true;
        }
        // Only a box kept for its Cancelled or Failed rows can be dismissed.
        if !should_show(snapshot)
            && !state.projects.basics_unfinished.is_empty()
            && buttons.add(PenButton::new("Dismiss")).clicked()
        {
            clicks.dismiss = true;
        }
    });
}

/// What a row of the box shows besides its release.
struct RowState<'a> {
    /// The latest download of the row's release.
    task: Option<&'a Task>,
    /// A download of this session that has left the tasks: `Some(true)` cancelled,
    /// `Some(false)` failed.
    ended: Option<bool>,
    /// A build of the component is installed: the row cannot be ticked.
    installed: bool,
}

/// One row: checkbox, name, version, purpose, and the size or the download's progress.
/// Returns whether the checkbox was clicked.
fn basic_row(
    ui: &mut Ui,
    row: &Basic,
    ticked: &mut bool,
    shown: RowState,
    cancelling: &mut Cancelling,
    core: &CoreHandle,
) -> bool {
    let theme = theme();
    let RowState {
        task,
        ended,
        installed,
    } = shown;
    divider(ui);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 60.0), Sense::click());
    let painter = ui.painter();
    // An installed component offers no Retry: only a download still running is shown.
    let task = task.filter(|task| !installed || task.state == TaskState::Running);
    let locked = task.is_some() || ended.is_some() || installed;
    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 10.0, rect.center().y),
        Vec2::splat(16.0),
    );
    pen::paint_checkbox(painter, box_rect, *ticked, !locked);

    let text_left = rect.left() + 30.0;
    let name = painter.layout_no_wrap(
        row.release.kind.display_name().to_owned(),
        theme.bold(15.0),
        theme.ink,
    );
    let name_width = name.size().x;
    painter.galley(Pos2::new(text_left, rect.top() + 12.0), name, theme.ink);
    let mut version = row.release.version.clone();
    if !row.release.build.is_empty() {
        version = format!("{version} {}", row.release.build);
    } else if row.release.lts {
        version = format!("{version} LTS");
    }
    painter.text(
        Pos2::new(text_left + name_width + 5.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        version,
        theme.mono(12.0),
        theme.ink2,
    );
    painter.text(
        Pos2::new(text_left, rect.top() + 44.0),
        Align2::LEFT_CENTER,
        row.purpose,
        theme.body(12.0),
        theme.muted,
    );

    let right = Rect::from_min_max(Pos2::new(rect.right() - 120.0, rect.top()), rect.max);
    match task {
        None if installed => {
            painter.text(
                Pos2::new(rect.right(), rect.center().y),
                Align2::RIGHT_CENTER,
                "Installed",
                theme.body(12.0),
                theme.ok,
            );
        }
        None if ended.is_some() => {
            let mut right = ui.new_child(
                UiBuilder::new()
                    .max_rect(right)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            right.spacing_mut().item_spacing.x = 8.0;
            retry(&mut right, ended == Some(true), &row.release, core);
        }
        None => {
            let size = row.release.size.map(megabytes).unwrap_or_default();
            painter.text(
                Pos2::new(rect.right(), rect.center().y),
                Align2::RIGHT_CENTER,
                size,
                theme.body(12.0),
                theme.muted,
            );
        }
        Some(task) => task_status(ui, right, task, &row.release, cancelling, core),
    }
    if !locked
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    {
        *ticked = !*ticked;
        return true;
    }
    false
}

/// The right side of a row with a download: progress and Cancel, Retry, or Installed.
fn task_status(
    ui: &mut Ui,
    area: Rect,
    task: &Task,
    release: &Release,
    cancelling: &mut Cancelling,
    core: &CoreHandle,
) {
    let theme = theme();
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    match &task.state {
        TaskState::Running => {
            cancel::link(&mut right, cancelling, core, task.id, 12.0);
            let (bar, _) = right.allocate_exact_size(Vec2::new(60.0, 6.0), Sense::hover());
            let painter = right.painter();
            painter.rect_filled(bar, CornerRadius::same(3), theme.chip);
            let fraction = task.fraction().unwrap_or(0.0).clamp(0.0, 1.0);
            let mut done = bar;
            done.set_width(bar.width() * fraction);
            painter.rect_filled(done, CornerRadius::same(3), theme.primary);
        }
        TaskState::Done => {
            pen::text(&mut right, "Installed", theme.body(12.0), theme.ok);
        }
        TaskState::Failed { .. } | TaskState::Cancelled => {
            retry(
                &mut right,
                task.state == TaskState::Cancelled,
                release,
                core,
            );
        }
    }
}

/// Retry and the word "Cancelled" or "Failed" at the right of a row whose download ended.
///
/// * `right` - the right side of the row, laid out right to left.
/// * `cancelled` - it was cancelled rather than failed.
/// * `release` - what Retry downloads.
/// * `core` - for Retry.
fn retry(right: &mut Ui, cancelled: bool, release: &Release, core: &CoreHandle) {
    let theme = theme();
    if right
        .add(PenButton::new("Retry").size(ButtonSize::Tiny))
        .clicked()
    {
        send_install(core, release);
    }
    let word = if cancelled { "Cancelled" } else { "Failed" };
    pen::text(right, word, theme.body(12.0), theme.error_text);
}

/// Returns the running downloads that are not one of the box's rows. The Web proxy's Nginx
/// is left out: Install the Web proxy shows it, over this box.
///
/// * `snapshot` - the tasks.
/// * `rows` - the box's rows.
fn other_downloads<'a>(snapshot: &'a Snapshot, rows: &[Basic]) -> Vec<&'a Task> {
    snapshot
        .tasks
        .iter()
        .filter(|task| {
            let TaskKind::Install {
                kind,
                version,
                arch,
            } = &task.kind
            else {
                return false;
            };
            let is_row = rows.iter().any(|row| {
                row.release.kind == *kind
                    && row.release.version == *version
                    && row.release.arch == *arch
            });
            task.state == TaskState::Running && !is_row && *kind != ComponentKind::Nginx
        })
        .collect()
}

/// One line for a download that is not a row of the box: its name, the progress bar and
/// Cancel.
///
/// * `ui` - the box.
/// * `task` - the running download.
/// * `cancelling` - the tasks already asked to cancel.
/// * `core` - for Cancel.
fn other_download_row(ui: &mut Ui, task: &Task, cancelling: &mut Cancelling, core: &CoreHandle) {
    let theme = theme();
    divider(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
    let name = match &task.kind {
        TaskKind::Install { kind, version, .. } => {
            format!("{} {version}", kind.display_name())
        }
        _ => String::new(),
    };
    ui.painter().text(
        Pos2::new(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        format!("{name} · {}", task.step),
        theme.body(12.0),
        theme.ink2,
    );
    let area = Rect::from_min_max(Pos2::new(rect.right() - 120.0, rect.top()), rect.max);
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    cancel::link(&mut right, cancelling, core, task.id, 12.0);
    let (bar, _) = right.allocate_exact_size(Vec2::new(60.0, 6.0), Sense::hover());
    let painter = right.painter();
    painter.rect_filled(bar, CornerRadius::same(3), theme.chip);
    let fraction = task.fraction().unwrap_or(0.0).clamp(0.0, 1.0);
    let mut done = bar;
    done.set_width(bar.width() * fraction);
    painter.rect_filled(done, CornerRadius::same(3), theme.primary);
}

/// Returns the latest task that downloads a release: same component, version and processor.
fn task_of<'a>(snapshot: &'a Snapshot, release: &Release) -> Option<&'a Task> {
    snapshot.tasks.iter().rev().find(|task| match &task.kind {
        TaskKind::Install {
            kind,
            version,
            arch,
        } => *kind == release.kind && *version == release.version && *arch == release.arch,
        _ => false,
    })
}

/// Asks the core to download one component; for MySQL it also asks for the first instance,
/// which the core creates once the download has finished.
fn send_install(core: &CoreHandle, release: &Release) {
    core.send(Command::Install {
        kind: release.kind,
        version: release.version.clone(),
        arch: release.arch,
    });
    if release.kind == ComponentKind::Mysql {
        core.send(Command::AddInstance {
            engine: Engine::Mysql,
            name: format!(
                "mysql-{}",
                crate::ui::format::short_version(&release.version, 2)
            ),
            version: release.version.clone(),
            port: Some(pendevo_core::ports::Port(FIRST_MYSQL_PORT)),
            start_on_open: false,
        });
    }
}

/// A 1-point line in the chip colour across the box.
fn divider(ui: &mut Ui) {
    let theme = theme();
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, theme.chip);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(kind: ComponentKind, version: &str, build: &str, lts: bool) -> Release {
        Release {
            kind,
            version: version.to_owned(),
            build: build.to_owned(),
            urls: Vec::new(),
            sha256: None,
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: Some(1_000_000),
            archive: pendevo_core::catalog::ArchiveKind::Zip,
            root: None,
            skip: Vec::new(),
            file_name: None,
            lts,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        }
    }

    #[test]
    fn a_download_row_follows_only_the_task_of_its_processor() {
        use pendevo_core::builds::Arch;
        let mut x86 = release(ComponentKind::Php, "8.4.15", "NTS x86", false);
        x86.arch = Arch::X86;
        let x64 = release(ComponentKind::Php, "8.4.15", "NTS x64", false);
        let task = |id: u64, arch: Arch| Task {
            id,
            kind: TaskKind::Install {
                kind: ComponentKind::Php,
                version: "8.4.15".to_owned(),
                arch,
            },
            step: "Downloading".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        };
        let snapshot = Snapshot {
            tasks: vec![task(1, Arch::X64), task(2, Arch::X86)],
            ..Snapshot::default()
        };
        assert_eq!(task_of(&snapshot, &x64).map(|task| task.id), Some(1));
        assert_eq!(task_of(&snapshot, &x86).map(|task| task.id), Some(2));
        let found = crate::ui::pages::components::install_task(
            &snapshot,
            ComponentKind::Php,
            "8.4.15",
            Arch::X64,
        );
        assert_eq!(found.map(|task| task.id), Some(1));
    }

    /// The CA bundle download that Install component started greys out Install N components,
    /// so the box lists it with its progress and Cancel; a row's own download is not listed
    /// twice.
    #[test]
    fn a_download_started_elsewhere_is_listed_in_the_box() {
        use pendevo_core::builds::Arch;
        let php = release(ComponentKind::Php, "8.4.15", "NTS x64", false);
        let task = |id: u64, kind: ComponentKind, version: &str| Task {
            id,
            kind: TaskKind::Install {
                kind,
                version: version.to_owned(),
                arch: Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        };
        let snapshot = Snapshot {
            tasks: vec![
                task(1, ComponentKind::Php, "8.4.15"),
                task(2, ComponentKind::CaBundle, "2026-11-05"),
                task(3, ComponentKind::Nginx, "1.30.8"),
            ],
            ..Snapshot::default()
        };
        let rows = vec![Basic {
            release: php,
            purpose: "For PHP projects, with Composer",
        }];
        let listed: Vec<u64> = other_downloads(&snapshot, &rows)
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(listed, [2]);
    }

    #[test]
    fn basics_pick_the_newest_suitable_releases() {
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![
            release(ComponentKind::Nginx, "1.30.8", "", false),
            release(ComponentKind::Php, "8.5.0", "TS x64", false),
            release(ComponentKind::Php, "8.4.15", "NTS x64", false),
            release(ComponentKind::Node, "25.2.0", "", false),
            release(ComponentKind::Node, "24.11.0", "", true),
            release(ComponentKind::Mysql, "9.5.0", "", false),
            release(ComponentKind::Mysql, "8.4.7", "", false),
        ];
        let picked: Vec<String> = basics(&snapshot)
            .iter()
            .map(|basic| basic.release.version.clone())
            .collect();
        assert_eq!(picked, ["8.4.15", "24.11.0", "8.4.7"]);
        assert!(should_show(&snapshot));
    }

    /// An installed build of a component, for `should_show`.
    fn installed(kind: ComponentKind) -> pendevo_core::api::InstalledComponent {
        pendevo_core::api::InstalledComponent {
            kind,
            id: Some(format!("{}-1", kind.folder_name())),
            folder_name: kind.folder_name().to_owned(),
            folder: std::path::PathBuf::new(),
            version: "1.0".to_owned(),
            build: String::new(),
            added_by_hand: false,
            health: pendevo_core::builds::detect::Health::Ready,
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
        }
    }

    /// The last running row is cancelled while PHP is already installed: the box stays with the
    /// Cancelled row (and Retry) after the task has left the snapshot, until a Retry runs or
    /// the user dismisses it.
    #[test]
    fn a_cancelled_row_keeps_the_box_until_retry_or_dismiss() {
        use pendevo_core::builds::Arch;
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![
            release(ComponentKind::Php, "8.4.15", "NTS x64", false),
            release(ComponentKind::Mysql, "8.4.7", "", false),
        ];
        snapshot.components.installed = vec![
            installed(ComponentKind::Nginx),
            installed(ComponentKind::Php),
        ];
        let mysql = |state: TaskState| Task {
            id: 3,
            kind: TaskKind::Install {
                kind: ComponentKind::Mysql,
                version: "8.4.7".to_owned(),
                arch: Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state,
        };
        let mut projects = ProjectsState::default();
        snapshot.tasks = vec![mysql(TaskState::Running)];
        assert!(visible(&mut projects, &snapshot));

        snapshot.tasks = vec![mysql(TaskState::Cancelled)];
        assert!(visible(&mut projects, &snapshot), "the box vanished");
        snapshot.tasks.clear();
        assert!(
            visible(&mut projects, &snapshot),
            "the box left with the task"
        );
        assert_eq!(projects.basics_unfinished, [(ComponentKind::Mysql, true)]);

        // Retry: the row runs again and is no longer kept.
        snapshot.tasks = vec![mysql(TaskState::Running)];
        assert!(visible(&mut projects, &snapshot));
        assert!(projects.basics_unfinished.is_empty());

        // Failed, then dismissed.
        snapshot.tasks = vec![mysql(TaskState::Failed {
            message: "network".to_owned(),
        })];
        assert!(visible(&mut projects, &snapshot));
        snapshot.tasks.clear();
        projects.basics_unfinished.clear();
        assert!(!visible(&mut projects, &snapshot));
    }

    /// A kind installed after it was ticked drops out of the ticked set, so Install sends no
    /// install for it again.
    #[test]
    fn an_installed_component_is_never_installed_again() {
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![
            release(ComponentKind::Php, "8.4.15", "NTS x64", false),
            release(ComponentKind::Mysql, "8.4.7", "", false),
        ];
        snapshot.components.installed = vec![installed(ComponentKind::Nginx)];
        let mut projects = ProjectsState {
            basics_ticked: vec![ComponentKind::Php, ComponentKind::Mysql],
            ..ProjectsState::default()
        };
        let rows = basics(&snapshot);
        assert_eq!(installable_ticked(&projects, &snapshot, &rows).len(), 2);
        snapshot
            .components
            .installed
            .push(installed(ComponentKind::Php));
        let sent: Vec<ComponentKind> = installable_ticked(&projects, &snapshot, &rows)
            .iter()
            .map(|row| row.release.kind)
            .collect();
        assert_eq!(sent, [ComponentKind::Mysql]);
        visible(&mut projects, &snapshot);
        assert_eq!(projects.basics_ticked, [ComponentKind::Mysql]);
    }

    /// Dismiss hides the box at once, even while the cancelled task is still in the snapshot;
    /// a project clears the rows kept for Retry.
    #[test]
    fn dismiss_hides_the_box_while_the_cancelled_task_is_still_shown() {
        use pendevo_core::builds::Arch;
        let mut snapshot = Snapshot::default();
        snapshot.components.catalog = vec![release(ComponentKind::Mysql, "8.4.7", "", false)];
        snapshot.components.installed = vec![
            installed(ComponentKind::Nginx),
            installed(ComponentKind::Php),
        ];
        snapshot.tasks = vec![Task {
            id: 3,
            kind: TaskKind::Install {
                kind: ComponentKind::Mysql,
                version: "8.4.7".to_owned(),
                arch: Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        }];
        let mut projects = ProjectsState::default();
        assert!(visible(&mut projects, &snapshot));
        snapshot.tasks[0].state = TaskState::Cancelled;
        assert!(visible(&mut projects, &snapshot));
        let rows = basics(&snapshot);
        dismiss(&mut projects, &snapshot, &rows);
        assert!(!visible(&mut projects, &snapshot), "Dismiss did nothing");
        assert!(!visible(&mut projects, &snapshot));
        assert!(projects.basics_unfinished.is_empty());

        // A failed download that is kept, then a project is created: the kept row goes.
        snapshot.tasks[0].id = 4;
        snapshot.tasks[0].state = TaskState::Failed {
            message: "network".to_owned(),
        };
        projects.basics_shown = true;
        assert!(visible(&mut projects, &snapshot));
        assert!(!projects.basics_unfinished.is_empty());
        snapshot.tasks.clear();
        snapshot.projects = crate::dev::fixtures::snapshot("1.1").projects;
        assert!(!snapshot.projects.is_empty());
        assert!(!visible(&mut projects, &snapshot));
        assert!(projects.basics_unfinished.is_empty());
    }

    #[test]
    fn the_box_stays_with_only_nginx_and_the_ca_bundle_installed() {
        let mut snapshot = Snapshot::default();
        snapshot.components.installed = vec![
            installed(ComponentKind::Nginx),
            installed(ComponentKind::CaBundle),
        ];
        assert!(should_show(&snapshot));
        snapshot
            .components
            .installed
            .push(installed(ComponentKind::Php));
        assert!(!should_show(&snapshot));
    }
}
