// 2.1c, 2.1cb, 2.1cm, 2.1cr, 2.1cu, 2.1i, 2.1id, 2.1ir, 2.1m: the Copy menu of a database row
// and the connection strip under an instance's header (2.1cu: the Meilisearch strip in search.rs).

//! Connection details of a database: which user connects, and the URL and `.env` lines a
//! project puts in its config. They live in the core, so the `pendevo db create` command
//! prints the same lines as the row's Copy menu. That menu is here (design updates BZ), and
//! the connection strip under an instance's header: the address with Copy Address (on Redis
//! also Copy password), Adminer and HeidiSQL, on MongoDB the Compass link; the frame and the
//! address the Meilisearch strip shares.

use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Pos2, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, InstanceView, OpenTarget, ProcessState, Snapshot, Task, TaskKind,
    TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::connection::MASK;
use pendevo_core::databases::instance::{Engine, Instance, major};
use pendevo_core::databases::tools::{
    COMPASS_DOWNLOAD, HEIDISQL_DOWNLOAD, adminer_domain, login_of,
};

pub use pendevo_core::databases::connection::{
    Login, covers, env_lines, login_for, meilisearch_env_lines, url,
};

use crate::app::UiState;
use crate::ui::pages::databases::search;
use crate::ui::pen::{self, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// The oldest MongoDB major version MongoDB Compass connects to.
const COMPASS_OLDEST_MAJOR: u32 = 7;

/// Height of a line of the connection strip.
const STRIP_LINE: f32 = 28.0;

/// Width of the Copy menu of a database row.
const ROW_MENU_WIDTH: f32 = 300.0;

/// The hint under the connection URL in the info mark's tooltip.
const LOCALHOST_HINT: &str = "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where the server does not listen.";

/// A tooltip of the connection strip the design preview shows without a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripTip {
    /// Get Compass: what Compass is and its download page.
    Compass,
    /// The Master key off chip of a Meilisearch instance.
    KeyOff,
    /// The open Copy key menu of a Meilisearch instance, its Master key item drawn as
    /// hovered.
    KeyMenu,
}

/// Draws the connection strip of an instance (design updates BZ): `127.0.0.1:<port>`, Copy
/// Address, on Redis with a password Copy password, and for the SQL engines Adminer and
/// HeidiSQL (Install HeidiSQL when it is missing) with the Adminer download on a second line;
/// for MongoDB the Compass link. A Meilisearch instance gets its own strip.
///
/// * `ui` - the detail area, under the header.
/// * `state` - the UI state: the cancelled tasks and the tooltip the preview pins.
/// * `snapshot` - where HeidiSQL and Compass are, the Adminer build and its download.
/// * `core` - for Adminer, HeidiSQL and Compass.
/// * `view` - the instance.
pub fn strip(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
) {
    let instance = &view.instance;
    if instance.engine == Engine::Meilisearch {
        search::strip(ui, state, core, view);
        return;
    }
    let is_sql = instance.engine.is_sql();
    let is_mongodb = instance.engine == Engine::Mongodb;
    let has_password = instance.engine == Engine::Redis && instance.config.password.is_some();
    let heidisql_installed = snapshot.heidisql.is_some();
    let adminer_ready = adminer_installed(snapshot);
    let adminer_task = adminer_download(snapshot);
    // Without a user of its own, MongoDB's Compass opens its first database.
    let database = login_of(instance)
        .1
        .or_else(|| view.databases.first().map(|info| info.name.clone()));
    let running = view.state == ProcessState::Running;
    let compass = is_mongodb.then(|| compass_state(snapshot, view));
    let pinned = state.databases.preview_strip_tip;
    let address_text = format!("127.0.0.1:{}", instance.port.0);
    strip_frame(ui, |ui| {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(width, STRIP_LINE),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if is_sql {
                    heidisql_button(ui, core, &instance.name, heidisql_installed, running);
                    adminer_button(
                        ui,
                        core,
                        instance,
                        adminer_ready,
                        adminer_task,
                        running,
                        &snapshot.settings.proxy.domain_suffix,
                    );
                }
                if let Some(compass) = compass {
                    let pinned_tip = pinned == Some(StripTip::Compass);
                    compass_link(ui, core, view, database.as_deref(), compass, pinned_tip);
                    ui.add_space(4.0);
                }
                if has_password
                    && ui
                        .add(PenButton::new("Copy password").size(ButtonSize::Row))
                        .clicked()
                {
                    ui.ctx().copy_text(login_for(instance, None, true).password);
                }
                let copy_address = ui
                    .add(PenButton::new("Copy Address").size(ButtonSize::Row))
                    .on_hover_text(format!("Copies {address_text}"));
                if copy_address.clicked() {
                    ui.ctx().copy_text(address_text.clone());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    pen::text(ui, &address_text, theme().mono(12.0), theme().ink);
                });
            },
        );
        if is_sql && let Some(task) = adminer_task {
            ui.add_space(6.0);
            adminer_progress(ui, core, task, &mut state.cancelling);
        }
    });
}

/// What an item of a database row's Copy menu copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowValue {
    EnvLines,
    Url,
    DatabaseName,
    User,
    Password,
}

/// One item of a database row's Copy menu.
struct RowItem {
    value: RowValue,
    title: &'static str,
    /// The grey line under the name, with a password masked.
    line: String,
}

/// Returns the items of a database row's Copy menu, top to bottom (design updates BZ.4):
/// .env lines and URL, then Database name, User and Password. Password is left out when the
/// user has none; User and Password are left out when nobody signs in (MongoDB with
/// authentication off). Nothing is decrypted.
///
/// * `instance` - the instance of the row.
/// * `database` - the database of the row.
fn row_items(instance: &Instance, database: &str) -> Vec<RowItem> {
    let shown = login_for(instance, Some(database), false);
    let env_line = if instance.engine == Engine::Mongodb {
        "For Laravel with mongodb/laravel-mongodb".to_owned()
    } else {
        env_lines(instance, &shown, database)
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(name, _)| name)
            .collect::<Vec<&str>>()
            .join(", ")
    };
    let mut items = vec![
        RowItem {
            value: RowValue::EnvLines,
            title: ".env lines",
            line: env_line,
        },
        RowItem {
            value: RowValue::Url,
            title: "URL",
            line: url(instance, &shown, Some(database)),
        },
        RowItem {
            value: RowValue::DatabaseName,
            title: "Database name",
            line: database.to_owned(),
        },
    ];
    if !shown.user.is_empty() {
        items.push(RowItem {
            value: RowValue::User,
            title: "User",
            line: shown.user,
        });
    }
    if !shown.password.is_empty() {
        items.push(RowItem {
            value: RowValue::Password,
            title: "Password",
            line: MASK.to_owned(),
        });
    }
    items
}

/// Returns what an item of a database row's Copy menu puts on the clipboard, with the
/// password in clear.
///
/// * `instance` - the instance of the row.
/// * `database` - the database of the row.
/// * `value` - the item.
fn row_value(instance: &Instance, database: &str, value: RowValue) -> String {
    let login = |reveal| login_for(instance, Some(database), reveal);
    match value {
        RowValue::EnvLines => env_lines(instance, &login(true), database),
        RowValue::Url => url(instance, &login(true), Some(database)),
        RowValue::DatabaseName => database.to_owned(),
        RowValue::User => login(false).user,
        RowValue::Password => login(true).password,
    }
}

/// Draws Copy ▾ of a database row and, while it is open, its menu under it, or above it when
/// there is no room below (design updates BZ.4, 2.1id). Choosing an item copies its value and
/// closes the menu; a click outside closes it too.
///
/// * `ui` - the row's buttons, right to left.
/// * `state` - the UI state: which row's menu is open.
/// * `instance` - the instance of the row.
/// * `database` - the database of the row.
pub(super) fn copy_menu(ui: &mut Ui, state: &mut UiState, instance: &Instance, database: &str) {
    let row = (instance.name.clone(), database.to_owned());
    let was_open = state.databases.row_menu.as_ref() == Some(&row);
    let button = ui
        .add(
            PenButton::new("Copy")
                .size(ButtonSize::Row)
                .trailing_icon(icon::CARET_DOWN)
                .selected(was_open),
        )
        .accessible_name(format!("Copy {database}"));
    if button.clicked() {
        state.databases.row_menu = if was_open { None } else { Some(row.clone()) };
    }
    let mut open = state.databases.row_menu.as_ref() == Some(&row);
    if !open {
        return;
    }
    let highlight_first = state.databases.preview_menu_highlight;
    let mut picked = None;
    egui::Popup::from_response(&button)
        .id(egui::Id::unique(("copy-menu", &row)))
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_END)
        .align_alternatives(&[egui::RectAlign::TOP_END])
        .gap(4.0)
        .width(ROW_MENU_WIDTH)
        .frame(pen::popup_frame(Margin::same(4)))
        .show(|ui| {
            // The 4-point padding and the border are inside the menu's width.
            ui.set_width(ROW_MENU_WIDTH - 10.0);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (position, item) in row_items(instance, database).iter().enumerate() {
                if item.value == RowValue::DatabaseName {
                    menu_separator(ui);
                }
                let highlight = highlight_first && position == 0;
                if search::key_item(ui, item.title, &item.line, true, true, highlight) {
                    picked = Some(item.value);
                }
            }
        });
    if let Some(value) = picked {
        ui.ctx().copy_text(row_value(instance, database, value));
        open = false;
    }
    if !open {
        state.databases.row_menu = None;
    }
}

/// Draws the line between two groups of menu items.
///
/// * `ui` - the menu.
fn menu_separator(ui: &mut Ui) {
    let theme = theme();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        egui::Stroke::new(theme.stroke_line, theme.divider),
    );
}

/// Draws HeidiSQL, or Install HeidiSQL when HeidiSQL is missing.
///
/// * `ui` - the strip's line, right to left.
/// * `core` - for opening HeidiSQL or its download page.
/// * `instance` - the instance's name.
/// * `installed` - whether HeidiSQL is installed.
/// * `running` - whether the instance runs.
fn heidisql_button(ui: &mut Ui, core: &CoreHandle, instance: &str, installed: bool, running: bool) {
    if installed {
        let heidi = ui.add(
            PenButton::new("HeidiSQL")
                .size(ButtonSize::Row)
                .enabled(running),
        );
        let heidi = if running {
            heidi.on_hover_text("Opens HeidiSQL with this connection")
        } else {
            heidi.on_disabled_hover_text("Start the instance first")
        };
        if heidi.clicked() {
            core.send(Command::OpenHeidiSql(instance.to_owned()));
        }
    } else {
        let install = ui
            .add(PenButton::new("Install HeidiSQL").size(ButtonSize::Row))
            .on_hover_text("Opens the HeidiSQL download page");
        if install.clicked() {
            core.send(Command::Open(OpenTarget::Url(HEIDISQL_DOWNLOAD.to_owned())));
        }
    }
}

/// Draws Adminer: "Adminer ↓" while Adminer is not installed (a click downloads it first),
/// greyed while it downloads.
///
/// * `ui` - the strip's line, right to left.
/// * `core` - for opening Adminer.
/// * `instance` - the instance.
/// * `ready` - whether a usable Adminer build is installed.
/// * `download` - the running Adminer download, if any.
/// * `running` - whether the instance runs.
/// * `suffix` - the domain suffix: Adminer opens at `adminer.<suffix>`.
fn adminer_button(
    ui: &mut Ui,
    core: &CoreHandle,
    instance: &Instance,
    ready: bool,
    download: Option<&Task>,
    running: bool,
    suffix: &str,
) {
    if download.is_some() {
        // The progress shows on the strip's second line.
        ui.add(
            PenButton::new("Adminer ↓")
                .size(ButtonSize::Row)
                .enabled(false),
        )
        .on_disabled_hover_text("Adminer is downloading; it opens when the download ends.");
        return;
    }
    let label = if ready { "Adminer" } else { "Adminer ↓" };
    let mut adminer = ui.add(PenButton::new(label).size(ButtonSize::Row).enabled(running));
    adminer = if !running {
        adminer.on_disabled_hover_text("Start the instance first")
    } else if ready {
        adminer.on_hover_text(adminer_tip(instance, suffix))
    } else {
        adminer.on_hover_text(
            "Downloads Adminer first (about 0.5 MB), then opens it. Manage it in Components.",
        )
    };
    if adminer.clicked() {
        core.send(Command::OpenAdminer(instance.name.clone()));
    }
}

/// Returns the tooltip of the Adminer button, which names the user Adminer signs in as.
///
/// * `instance` - a SQL instance.
/// * `suffix` - the domain suffix.
fn adminer_tip(instance: &Instance, suffix: &str) -> String {
    format!(
        "Opens Adminer at {}, signed in as {}",
        adminer_domain(suffix),
        login_of(instance).0
    )
}

/// Draws what the strip of a MongoDB instance offers for MongoDB Compass: the Get Compass link
/// with its tooltip, the Open in Compass link, or the line that Compass needs MongoDB 7.0.
///
/// * `ui` - the strip's line, right to left.
/// * `core` - for opening Compass or its download page.
/// * `view` - the MongoDB instance.
/// * `database` - the database Compass opens.
/// * `compass` - what the strip offers.
/// * `pinned_tip` - show the Get Compass tooltip without a pointer (design preview only).
fn compass_link(
    ui: &mut Ui,
    core: &CoreHandle,
    view: &InstanceView,
    database: Option<&str>,
    compass: Compass,
    pinned_tip: bool,
) {
    let theme = theme();
    let running = view.state == ProcessState::Running;
    match compass {
        Compass::Installed if running => {
            let open = external_link(ui, "Open in Compass")
                .on_hover_text("Opens MongoDB Compass with this connection");
            if open.clicked() {
                core.send(Command::OpenCompass {
                    instance: view.instance.name.clone(),
                    database: database.map(str::to_owned),
                });
            }
        }
        Compass::Installed => {
            pen::text(ui, "Open in Compass", theme.body(12.0), theme.disabled)
                .on_hover_text("Start the instance first");
        }
        Compass::Missing => {
            let link = external_link(ui, "Get Compass");
            if pinned_tip {
                link.show_tooltip_ui(compass_tip);
            }
            if link.on_hover_ui(compass_tip).clicked() {
                core.send(Command::Open(OpenTarget::Url(COMPASS_DOWNLOAD.to_owned())));
            }
        }
        Compass::TooOld => {
            pen::text(
                ui,
                "Compass needs MongoDB 7.0 or newer.",
                theme.body(12.0),
                theme.muted,
            );
        }
    }
}

/// Draws the tooltip of Get Compass: what Compass is, then its download page.
///
/// * `ui` - the tooltip.
fn compass_tip(ui: &mut Ui) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 2.0;
    pen::text(
        ui,
        "Browse your data with MongoDB Compass, MongoDB's free app.",
        theme.body(12.0),
        theme.ink2,
    );
    pen::text(ui, COMPASS_DOWNLOAD, theme.mono(12.0), theme.muted);
}

/// Draws the frame of a connection strip: a white card, 7 points above and below its lines.
///
/// * `ui` - the detail area.
/// * `content` - draws the lines.
pub(super) fn strip_frame(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let margin = Margin {
        left: 14,
        right: 10,
        top: 7,
        bottom: 7,
    };
    pen::card(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        content(ui);
    });
}

/// Draws the left part of the Meilisearch strip: `127.0.0.1:<port>` and the info mark whose
/// tooltip has the URL and the 127.0.0.1 hint.
///
/// * `ui` - the strip's line, left to right.
/// * `port` - the instance's port.
/// * `url` - the address as a URL.
pub(super) fn address(ui: &mut Ui, port: u16, url: &str) {
    let theme = theme();
    ui.spacing_mut().item_spacing.x = 6.0;
    let start = pen::text(ui, format!("127.0.0.1:{port}"), theme.mono(12.0), theme.ink)
        .rect
        .left();
    ui.add_space(2.0);
    let mark = info_mark(ui);
    // The tooltip opens under the address's left edge, not under the mark (design 2.1c).
    let anchor = egui::Rect::from_min_max(
        Pos2::new(start, mark.rect.top()),
        Pos2::new(mark.rect.right(), mark.rect.bottom() + 4.0),
    );
    let mut tooltip = egui::Tooltip::for_enabled(&mark);
    tooltip.popup = tooltip
        .popup
        .anchor(anchor)
        .align(egui::RectAlign::BOTTOM_START);
    tooltip.show(|ui| {
        ui.set_width(316.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        pen::text(ui, url, theme.mono(12.0), theme.ink);
        pen::wrapped(ui, LOCALHOST_HINT, theme.body(12.0), theme.ink2);
    });
}

/// Draws a 15-point circled i in the muted colour.
///
/// * `ui` - where to draw.
///
/// Returns its response, for the tooltip.
fn info_mark(ui: &mut Ui) -> egui::Response {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
    let response = response.accessible_name("Connection details");
    let painter = ui.painter();
    let center = rect.center();
    let stroke = egui::Stroke::new(1.25, theme.muted);
    painter.circle_stroke(center, 5.6, stroke);
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - 0.4),
            Pos2::new(center.x, center.y + 3.1),
        ],
        stroke,
    );
    painter.circle_filled(Pos2::new(center.x, center.y - 2.6), 0.75, theme.muted);
    response
}

/// Draws the line under the strip's first line while Adminer downloads: a spinner,
/// "Downloading Adminer · 60%" and Cancel (Cancelling… once clicked), at the right under the
/// Adminer button.
///
/// * `ui` - the strip.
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

/// Draws a 12-point link followed by a painted ↗ (the fonts have no such arrow), as one
/// widget, so it keeps its order in a right-to-left line.
///
/// * `ui` - where to draw.
/// * `text` - the link text.
///
/// Returns the response of the link and its arrow together.
fn external_link(ui: &mut Ui, text: &str) -> egui::Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(12.0), theme.primary);
    let size = Vec2::new(galley.size().x + 3.0 + 9.0, galley.size().y.max(12.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
    let color = if response.hovered() {
        theme.primary_dark
    } else {
        theme.primary
    };
    let painter = ui.painter();
    painter.galley(
        Pos2::new(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    let arrow = egui::Rect::from_min_size(
        Pos2::new(rect.right() - 9.0, rect.center().y - 6.0),
        Vec2::new(9.0, 12.0),
    );
    let stroke = egui::Stroke::new(1.2, color);
    let bottom_left = Pos2::new(arrow.left() + 1.0, arrow.center().y + 3.5);
    let top_right = Pos2::new(arrow.right() - 1.0, arrow.center().y - 3.5);
    painter.line_segment([bottom_left, top_right], stroke);
    painter.line_segment(
        [top_right, Pos2::new(top_right.x - 4.5, top_right.y)],
        stroke,
    );
    painter.line_segment(
        [top_right, Pos2::new(top_right.x, top_right.y + 4.5)],
        stroke,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What the strip of a MongoDB instance offers for MongoDB Compass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compass {
    /// Compass is installed: Open in Compass.
    Installed,
    /// Compass is not installed: Get Compass.
    Missing,
    /// The instance runs a MongoDB older than 7.0, which Compass does not connect to.
    TooOld,
}

/// Returns what the strip offers for MongoDB Compass.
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

/// Draws a chip of the strip: 22 points high, 12-point text, radius 5.
///
/// * `ui` - the strip's line.
/// * `text` - the chip's text.
/// * `fill` - its background.
/// * `color` - its text colour.
///
/// Returns its response, for a tooltip.
pub(super) fn chip(
    ui: &mut Ui,
    text: &str,
    fill: egui::Color32,
    color: egui::Color32,
) -> egui::Response {
    let theme = theme();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme.body(12.0), color);
    let size = Vec2::new((galley.size().x + 16.0).round(), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(theme.radius_chip), fill);
    painter.galley(
        Pos2::new(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response.accessible_name(text)
}

#[cfg(test)]
mod tests {
    use pendevo_core::databases::admin::Access;
    use pendevo_core::databases::instance::DbUser;
    use pendevo_core::databases::secret::Secret;
    use pendevo_core::ports::Port;

    use super::*;

    fn instance(engine: Engine) -> Instance {
        Instance {
            pinned_build: None,
            name: "shop-db".to_owned(),
            engine,
            version: "8.4.11".to_owned(),
            port: Port(3307),
            start_on_open: false,
            initialized: true,
            admin_password: None,
            root_password: None,
            users: Vec::new(),
            config: Default::default(),
        }
    }

    fn shop_user() -> DbUser {
        DbUser {
            name: "shop".to_owned(),
            password: Secret::protect("open-sesame").expect("DPAPI works for the test user"),
            access: Access::Databases(vec!["shop".to_owned()]),
        }
    }

    fn lines(instance: &Instance) -> Vec<(&'static str, String)> {
        row_items(instance, "shop")
            .into_iter()
            .map(|item| (item.title, item.line))
            .collect()
    }

    #[test]
    fn row_menu_of_a_user_with_a_password_masks_it_until_it_is_copied() {
        let mut mysql = instance(Engine::Mysql);
        mysql.users.push(shop_user());
        assert_eq!(
            lines(&mysql),
            [
                (
                    ".env lines",
                    "DB_HOST, DB_PORT, DB_USER, DB_PASSWORD, DB_NAME, DATABASE_URL".to_owned()
                ),
                ("URL", format!("mysql://shop:{MASK}@127.0.0.1:3307/shop")),
                ("Database name", "shop".to_owned()),
                ("User", "shop".to_owned()),
                ("Password", MASK.to_owned()),
            ]
        );
        assert_eq!(row_value(&mysql, "shop", RowValue::Password), "open-sesame");
        assert_eq!(row_value(&mysql, "shop", RowValue::User), "shop");
        assert_eq!(row_value(&mysql, "shop", RowValue::DatabaseName), "shop");
        assert_eq!(
            row_value(&mysql, "shop", RowValue::Url),
            "mysql://shop:open-sesame@127.0.0.1:3307/shop"
        );
        assert!(
            row_value(&mysql, "shop", RowValue::EnvLines).contains("DB_PASSWORD=open-sesame\n")
        );
    }

    #[test]
    fn row_menu_has_no_password_item_when_the_user_has_none() {
        let titles: Vec<&str> = lines(&instance(Engine::Mysql))
            .into_iter()
            .map(|(title, _)| title)
            .collect();
        assert_eq!(titles, [".env lines", "URL", "Database name", "User"]);
    }

    #[test]
    fn row_menu_of_mongodb_without_authentication_has_no_user_or_password() {
        assert_eq!(
            lines(&instance(Engine::Mongodb)),
            [
                (
                    ".env lines",
                    "For Laravel with mongodb/laravel-mongodb".to_owned()
                ),
                ("URL", "mongodb://127.0.0.1:3307/shop".to_owned()),
                ("Database name", "shop".to_owned()),
            ]
        );
    }

    #[test]
    fn adminer_tooltip_names_the_user_adminer_signs_in_as() {
        let mut mysql = instance(Engine::Mysql);
        assert!(adminer_tip(&mysql, "localhost").ends_with("signed in as root"));
        mysql.users.push(shop_user());
        assert_eq!(
            adminer_tip(&mysql, "localhost"),
            "Opens Adminer at adminer.localhost, signed in as shop"
        );
    }
}
