// 2.1, 2.1x, 2.1m, 2.1mb, 2.1s: the connection details behind Copy URL, Copy .env and the
// connection box.

//! Connection details of a database: which user connects, and the URL and `.env` lines a
//! project puts in its config. They live in the core, so the `pendevo db create` command
//! prints the same lines as Copy .env. Also the connection box under an instance's cards:
//! the connection string with Copy, Adminer and HeidiSQL, or on MongoDB Open in Compass
//! (design updates AI), and the frame and Copy .env tooltip the Meilisearch box shares.

use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Pos2, Sense, Ui, Vec2};
use pendevo_core::api::{
    Command, CoreHandle, InstanceView, OpenTarget, ProcessState, Snapshot, Task, TaskKind,
    TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::instance::{Engine, major};
use pendevo_core::databases::tools::{COMPASS_DOWNLOAD, HEIDISQL_DOWNLOAD};

pub use pendevo_core::databases::connection::{
    Login, covers, env_lines, login_for, meilisearch_env_lines, url,
};

use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// The oldest MongoDB major version MongoDB Compass connects to.
const COMPASS_OLDEST_MAJOR: u32 = 7;

/// Draws the connection box: who connects, the masked connection string, Copy, and for
/// the SQL engines the Adminer and HeidiSQL buttons (Install HeidiSQL when it is missing);
/// for MongoDB Open in Compass, or the Get Compass line when Compass is not installed
/// (design updates AI.6); then the 127.0.0.1 hint.
///
/// * `ui` - the detail area.
/// * `core` - for Adminer, HeidiSQL and Compass.
/// * `view` - the instance.
/// * `snapshot` - where HeidiSQL and Compass are, the Adminer build and its download.
/// * `cancelling` - the tasks already asked to cancel.
pub fn connection_box(
    ui: &mut Ui,
    core: &CoreHandle,
    view: &InstanceView,
    snapshot: &Snapshot,
    cancelling: &mut Cancelling,
) {
    let theme = theme();
    let instance = &view.instance;
    let is_sql = instance.engine.is_sql();
    let is_mongodb = instance.engine == Engine::Mongodb;
    let heidisql_installed = snapshot.heidisql.is_some();
    let adminer_ready = adminer_installed(snapshot);
    let adminer_task = adminer_download(snapshot);
    let mut database = instance.users.first().and_then(|user| match &user.access {
        Access::Databases(names) => names.first().cloned(),
        Access::All => None,
    });
    if is_mongodb && database.is_none() {
        // Without a user of its own, MongoDB's box shows its first database.
        database = view.databases.first().map(|info| info.name.clone());
    }
    let shown = login_for(instance, database.as_deref(), false);
    let shown_url = url(instance, &shown, database.as_deref());
    let label = if is_mongodb && shown.user.is_empty() {
        database.clone().unwrap_or_default()
    } else {
        shown.user
    };
    let running = view.state == ProcessState::Running;
    let compass = if is_mongodb {
        Some(compass_state(snapshot, view))
    } else {
        None
    };
    connection_card(ui, |ui| {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(width, 32.0), Layout::right_to_left(Align::Center), |ui| {
            if compass == Some(Compass::Installed) {
                let mut open = ui.add(PenButton::new("Open in Compass").enabled(running));
                if running {
                    open = open.on_hover_text("Opens MongoDB Compass with this connection");
                } else {
                    open = open.on_disabled_hover_text("Start the instance first");
                }
                if open.clicked() {
                    core.send(Command::OpenCompass {
                        instance: instance.name.clone(),
                        database: database.clone(),
                    });
                }
            }
            if is_sql {
                if heidisql_installed {
                    let heidi = PenButton::new("HeidiSQL").enabled(running);
                    if ui.add(heidi).clicked() {
                        core.send(Command::OpenHeidiSql(instance.name.clone()));
                    }
                } else if ui.add(PenButton::new("Install HeidiSQL")).clicked() {
                    core.send(Command::Open(OpenTarget::Url(HEIDISQL_DOWNLOAD.to_owned())));
                }
                if adminer_task.is_some() {
                    // The progress shows on its own line below, so the address keeps its room.
                    ui.add(PenButton::new("Adminer ↓").enabled(false))
                        .on_disabled_hover_text("Adminer is downloading; it opens when the download ends.");
                } else {
                    let label = if adminer_ready { "Adminer" } else { "Adminer ↓" };
                    let mut adminer = ui.add(PenButton::new(label).enabled(running));
                    if !running {
                        adminer = adminer.on_disabled_hover_text("Start the instance first");
                    } else if !adminer_ready {
                        adminer = adminer.on_hover_text(
                            "Downloads Adminer first (about 0.5 MB), then opens it. Manage it in Components.",
                        );
                    }
                    if adminer.clicked() {
                        core.send(Command::OpenAdminer(instance.name.clone()));
                    }
                }
            }
            if ui.add(PenButton::new("Copy")).clicked() {
                let login = login_for(instance, database.as_deref(), true);
                ui.ctx()
                    .copy_text(url(instance, &login, database.as_deref()));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if (is_sql || is_mongodb) && !label.is_empty() {
                    pen::text(ui, &label, theme.bold(12.0), theme.ink);
                }
                let room = ui.available_width() - 8.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(room, 30.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), theme.subtle);
                let mut job = egui::text::LayoutJob::simple(
                    shown_url.clone(),
                    theme.mono(12.0),
                    theme.ink2,
                    rect.width() - 20.0,
                );
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                ui.painter().galley(
                    Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
                    galley,
                    theme.ink2,
                );
            });
        });
        if is_sql && let Some(task) = adminer_task {
            ui.add_space(8.0);
            adminer_progress(ui, core, task, cancelling);
        }
        match compass {
            Some(Compass::Missing) => {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    pen::text(
                        ui,
                        "Browse your data with MongoDB Compass, MongoDB's free app.",
                        theme.body(12.0),
                        theme.muted,
                    );
                    if external_link(ui, "Get Compass").clicked() {
                        core.send(Command::Open(OpenTarget::Url(COMPASS_DOWNLOAD.to_owned())));
                    }
                });
            }
            Some(Compass::TooOld) => {
                ui.add_space(8.0);
                pen::text(
                    ui,
                    "Compass needs MongoDB 7.0 or newer.",
                    theme.body(12.0),
                    theme.muted,
                );
            }
            Some(Compass::Installed) | None => {}
        }
    });
}

/// Draws the line under the connection row while Adminer downloads: a spinner, "Downloading
/// Adminer · 60%" and Cancel (Cancelling… once clicked), at the right under the Adminer button.
///
/// * `ui` - the connection box.
/// * `core` - for the cancel.
/// * `task` - the Adminer download.
/// * `cancelling` - the tasks already asked to cancel.
fn adminer_progress(ui: &mut Ui, core: &CoreHandle, task: &Task, cancelling: &mut Cancelling) {
    let theme = theme();
    let label = match task.fraction() {
        Some(part) => format!(
            "Downloading Adminer · {}%",
            crate::ui::format::percent(part)
        ),
        None => "Downloading Adminer…".to_owned(),
    };
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, 20.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            cancel::link(ui, cancelling, core, task.id, 12.0);
            pen::text(ui, &label, theme.body(12.0), theme.muted);
            pen::spinner(ui, 14.0, theme.primary);
        },
    );
}

/// Returns whether a usable Adminer build is installed.
///
/// * `snapshot` - the installed builds.
pub fn adminer_installed(snapshot: &Snapshot) -> bool {
    snapshot
        .components
        .installed
        .iter()
        .any(|build| build.kind == ComponentKind::Adminer && build.is_usable())
}

/// Returns the running Adminer download, if any. Adminer has no Components tab, so the
/// Adminer button is the only place that shows it.
///
/// * `snapshot` - the tasks.
pub fn adminer_download(snapshot: &Snapshot) -> Option<&Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(
                &task.kind,
                TaskKind::Install {
                    kind: ComponentKind::Adminer,
                    ..
                }
            )
    })
}

/// Draws a 12-point link followed by a painted ↗ (the fonts have no such arrow), with the
/// download page as its tooltip.
///
/// * `ui` - a horizontal layout.
/// * `text` - the link text.
///
/// Returns the response of the link and its arrow together.
fn external_link(ui: &mut Ui, text: &str) -> egui::Response {
    let theme = theme();
    ui.spacing_mut().item_spacing.x = 3.0;
    let link = pen::link(ui, text, 12.0);
    let (rect, arrow) = ui.allocate_exact_size(Vec2::new(9.0, 12.0), Sense::click());
    let color = if link.hovered() || arrow.hovered() {
        theme.primary_dark
    } else {
        theme.primary
    };
    let stroke = egui::Stroke::new(1.2, color);
    let bottom_left = Pos2::new(rect.left() + 1.0, rect.center().y + 3.5);
    let top_right = Pos2::new(rect.right() - 1.0, rect.center().y - 3.5);
    let painter = ui.painter();
    painter.line_segment([bottom_left, top_right], stroke);
    painter.line_segment(
        [top_right, Pos2::new(top_right.x - 4.5, top_right.y)],
        stroke,
    );
    painter.line_segment(
        [top_right, Pos2::new(top_right.x, top_right.y + 4.5)],
        stroke,
    );
    let arrow = arrow.on_hover_cursor(egui::CursorIcon::PointingHand);
    link.union(arrow).on_hover_text(COMPASS_DOWNLOAD)
}

/// What the connection box of a MongoDB instance offers for MongoDB Compass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compass {
    /// Compass is installed: Open in Compass.
    Installed,
    /// Compass is not installed: the Get Compass line.
    Missing,
    /// The instance runs a MongoDB older than 7.0, which Compass does not connect to.
    TooOld,
}

/// Returns what the connection box offers for MongoDB Compass.
///
/// * `snapshot` - where Compass is, and the installed builds for the instance's version.
/// * `view` - the MongoDB instance.
fn compass_state(snapshot: &Snapshot, view: &InstanceView) -> Compass {
    let version = snapshot
        .components
        .version_of(view.instance.engine.component(), &view.instance.version);
    let too_old = major(&version)
        .parse::<u32>()
        .is_ok_and(|number| number < COMPASS_OLDEST_MAJOR);
    if too_old {
        Compass::TooOld
    } else if snapshot.compass.is_some() {
        Compass::Installed
    } else {
        Compass::Missing
    }
}

/// Draws the tooltip of a Copy .env: what it copies, then the lines.
///
/// * `ui` - the tooltip.
/// * `intro` - what the lines are for ("Copies the lines for …:").
/// * `lines` - the lines, with the password or key masked.
pub(super) fn env_tip(ui: &mut Ui, intro: &str, lines: &str) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 2.0;
    pen::text(ui, intro, theme.body(12.0), theme.ink2);
    for line in lines.lines() {
        pen::text(ui, line, theme.mono(12.0), theme.ink);
    }
}

/// Draws the frame of a connection box: a card with its rows, then the hint to connect to
/// 127.0.0.1.
///
/// * `ui` - the detail area.
/// * `content` - draws the rows.
pub(super) fn connection_card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let theme = theme();
    pen::card(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
        content(ui);
        ui.add_space(8.0);
        pen::wrapped(
            ui,
            "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where the server does not listen.",
            theme.body(12.0),
            theme.muted,
        );
    });
}
