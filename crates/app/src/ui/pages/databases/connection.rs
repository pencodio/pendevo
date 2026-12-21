// 2.1c, 2.1cb, 2.1cm, 2.1cr, 2.1cu, 2.1cv, 2.1cw, 2.1m: the connection details behind Copy URL and Copy .env,
// and the connection strip under an instance's header (2.1cu: the Meilisearch strip in search.rs).

//! Connection details of a database: which user connects, and the URL and `.env` lines a
//! project puts in its config. They live in the core, so the `pendevo db create` command
//! prints the same lines as Copy .env. Also the connection strip under an instance's header
//! (design updates BD, BY): the address and login with the 127.0.0.1 hint in an info mark, the
//! Copy menu (Address, URL, on Redis Password), Adminer and HeidiSQL, on MongoDB the Compass
//! link; the frame and the address the Meilisearch strip shares.

use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Pos2, Sense, Ui, Vec2};
use egui_phosphor::regular as icon;
use pendevo_core::api::{
    Command, CoreHandle, InstanceView, OpenTarget, ProcessState, Snapshot, Task, TaskKind,
    TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::connection::MASK;
use pendevo_core::databases::instance::{Engine, major};
use pendevo_core::databases::tools::{COMPASS_DOWNLOAD, HEIDISQL_DOWNLOAD, adminer_domain};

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

/// The hint under the connection URL in the info mark's tooltip.
const LOCALHOST_HINT: &str = "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where the server does not listen.";

/// A tooltip of the connection strip the design preview shows without a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripTip {
    /// The info mark: the masked URL and the 127.0.0.1 hint.
    Address,
    /// Get Compass: what Compass is and its download page.
    Compass,
    /// The Master key off chip of a Meilisearch instance.
    KeyOff,
    /// The open Copy key menu of a Meilisearch instance, its Master key item drawn as
    /// hovered.
    KeyMenu,
    /// The open Copy menu of the other engines' strip, its first item drawn as hovered.
    CopyMenu,
}

/// Draws the connection strip of an instance (design updates BD): `127.0.0.1:<port> · <login>`
/// with the info mark, the Copy ▾ menu (Address, URL and, on Redis with a password,
/// Password), and for the SQL engines Adminer and HeidiSQL (Install HeidiSQL when it is
/// missing) with the Adminer download on a second line; for MongoDB the Compass link. A
/// Meilisearch instance gets its own strip.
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
    let is_redis = instance.engine == Engine::Redis;
    let heidisql_installed = snapshot.heidisql.is_some();
    let adminer_ready = adminer_installed(snapshot);
    let adminer_task = adminer_download(snapshot);
    let mut database = instance.users.first().and_then(|user| match &user.access {
        Access::Databases(names) => names.first().cloned(),
        Access::All => None,
    });
    if is_mongodb && database.is_none() {
        // Without a user of its own, MongoDB's strip shows its first database.
        database = view.databases.first().map(|info| info.name.clone());
    }
    let shown = login_for(instance, database.as_deref(), false);
    let shown_url = url(instance, &shown, database.as_deref());
    let label = if is_mongodb && shown.user.is_empty() {
        database.clone().unwrap_or_default()
    } else {
        shown.user
    };
    let login = (is_sql || is_mongodb) && !label.is_empty();
    let running = view.state == ProcessState::Running;
    let compass = is_mongodb.then(|| compass_state(snapshot, view));
    let pinned = state.databases.preview_strip_tip;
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
                        &instance.name,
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
                let mut items = vec![
                    CopyItem {
                        title: "Address",
                        shown: format!("127.0.0.1:{}", instance.port.0),
                        copied: format!("127.0.0.1:{}", instance.port.0),
                    },
                    CopyItem {
                        title: "URL",
                        shown: shown_url.clone(),
                        copied: url(
                            instance,
                            &login_for(instance, database.as_deref(), true),
                            database.as_deref(),
                        ),
                    },
                ];
                if is_redis && let Some(secret) = instance.config.password.as_ref() {
                    items.push(CopyItem {
                        title: "Password",
                        shown: MASK.to_owned(),
                        copied: secret.reveal().unwrap_or_default(),
                    });
                }
                let highlight = pinned == Some(StripTip::CopyMenu);
                copy_menu(ui, state, &instance.name, &items, highlight);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let login = login.then_some(label.as_str());
                    let pinned_tip = pinned == Some(StripTip::Address);
                    address(ui, instance.port.0, login, &shown_url, pinned_tip);
                });
            },
        );
        if is_sql && let Some(task) = adminer_task {
            ui.add_space(6.0);
            adminer_progress(ui, core, task, &mut state.cancelling);
        }
    });
}

/// One item of the strip's Copy menu.
struct CopyItem {
    /// The bold name.
    title: &'static str,
    /// The grey line under the name: the value, with a password masked.
    shown: String,
    /// What a click puts on the clipboard.
    copied: String,
}

/// Draws Copy ▾ and, while it is open, its menu under it (design updates BY.2, 2.1cv): each
/// item a bold name over a grey line, drawn as the Copy key menu's items. Choosing an item
/// copies its value and closes the menu; a click outside closes it too.
///
/// * `ui` - the strip's line, right to left.
/// * `state` - the UI state: which instance's menu is open.
/// * `instance` - the instance's name.
/// * `items` - the menu's items, top to bottom.
/// * `highlight_first` - draw the first item as hovered (design preview only).
fn copy_menu(
    ui: &mut Ui,
    state: &mut UiState,
    instance: &str,
    items: &[CopyItem],
    highlight_first: bool,
) {
    let was_open = state.databases.copy_menu.as_deref() == Some(instance);
    let button = ui.add(
        PenButton::new("Copy")
            .size(ButtonSize::Row)
            .trailing_icon(icon::CARET_DOWN)
            .selected(was_open),
    );
    if button.clicked() {
        state.databases.copy_menu = if was_open {
            None
        } else {
            Some(instance.to_owned())
        };
    }
    let mut open = state.databases.copy_menu.as_deref() == Some(instance);
    if !open {
        return;
    }
    let mut picked = None;
    egui::Popup::from_response(&button)
        .id(egui::Id::unique(("copy-menu", instance)))
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_START)
        .gap(6.0)
        // The items, the 4-point padding and the border, as the design's CSS box.
        .width(search::KEY_MENU_WIDTH + 10.0)
        .frame(pen::popup_frame(Margin::same(4)))
        .show(|ui| {
            ui.set_width(search::KEY_MENU_WIDTH);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (position, item) in items.iter().enumerate() {
                let highlight = highlight_first && position == 0;
                if search::key_item(ui, item.title, &item.shown, true, highlight) {
                    picked = Some(item.copied.clone());
                }
            }
        });
    if let Some(text) = picked {
        ui.ctx().copy_text(text);
        open = false;
    }
    if !open {
        state.databases.copy_menu = None;
    }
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
/// * `instance` - the instance's name.
/// * `ready` - whether a usable Adminer build is installed.
/// * `download` - the running Adminer download, if any.
/// * `running` - whether the instance runs.
/// * `suffix` - the domain suffix: Adminer opens at `adminer.<suffix>`.
fn adminer_button(
    ui: &mut Ui,
    core: &CoreHandle,
    instance: &str,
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
        adminer.on_hover_text(format!(
            "Opens Adminer at {}, signed in as this user",
            adminer_domain(suffix)
        ))
    } else {
        adminer.on_hover_text(
            "Downloads Adminer first (about 0.5 MB), then opens it. Manage it in Components.",
        )
    };
    if adminer.clicked() {
        core.send(Command::OpenAdminer(instance.to_owned()));
    }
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

/// Draws the left part of a strip: `127.0.0.1:<port>`, " · " and the login when there is one,
/// and the info mark whose tooltip has the masked URL and the 127.0.0.1 hint.
///
/// * `ui` - the strip's line, left to right.
/// * `port` - the instance's port.
/// * `login` - the user (or MongoDB's database) projects connect as, if shown.
/// * `masked_url` - the connection URL with the password masked.
/// * `pinned_tip` - show the tooltip without a pointer (design preview only).
pub(super) fn address(
    ui: &mut Ui,
    port: u16,
    login: Option<&str>,
    masked_url: &str,
    pinned_tip: bool,
) {
    let theme = theme();
    ui.spacing_mut().item_spacing.x = 6.0;
    let start = pen::text(ui, format!("127.0.0.1:{port}"), theme.mono(12.0), theme.ink)
        .rect
        .left();
    if let Some(login) = login {
        pen::text(ui, "·", theme.body(12.0), theme.muted);
        pen::text(ui, login, theme.bold(12.0), theme.ink);
    }
    ui.add_space(2.0);
    let mark = info_mark(ui);
    // The tooltip opens under the address's left edge, not under the mark (design 2.1c).
    let anchor = egui::Rect::from_min_max(
        Pos2::new(start, mark.rect.top()),
        Pos2::new(mark.rect.right(), mark.rect.bottom() + 4.0),
    );
    let mut tooltip = if pinned_tip {
        egui::Tooltip::for_widget(&mark)
    } else {
        egui::Tooltip::for_enabled(&mark)
    };
    tooltip.popup = tooltip
        .popup
        .anchor(anchor)
        .align(egui::RectAlign::BOTTOM_START);
    tooltip.show(|ui| {
        ui.set_width(316.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        pen::text(ui, masked_url, theme.mono(12.0), theme.ink);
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
