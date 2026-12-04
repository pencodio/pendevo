// 2.1, 2.1x, 2.1p, 2.1m, 2.1mb: the Databases and Users cards and the connection box.

//! The cards under an instance's header (spec: 2.1): its databases with Copy URL, Copy .env,
//! Backup and Drop; its users with their access; and the connection string with Copy,
//! Adminer and HeidiSQL, or on MongoDB Open in Compass (design updates AI). MongoDB with
//! authentication off has one line instead of the users table.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2,
};
use pendevo_core::api::{
    Command, CoreHandle, GETTING_DATABASE_TOOLS_STEP, InstanceView, OpenTarget, ProcessState,
    Snapshot, Task, TaskKind, TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::admin::{ADMIN_USER, Access};
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::instance::major;
use pendevo_core::databases::postgres::SUPERUSER;
use pendevo_core::databases::tools::{COMPASS_DOWNLOAD, HEIDISQL_DOWNLOAD};

use crate::app::{Dialog, UiState};
use crate::ui::format;
use crate::ui::pages::databases::connection;
use crate::ui::pen::{self, ButtonKind, ButtonSize, PenButton};
use crate::ui::theme::theme;
use crate::ui::widgets::cancel::{self, Cancelling};

/// Height of a table row.
const ROW_HEIGHT: f32 = 45.0;

/// Height of a card's title bar.
const TITLE_HEIGHT: f32 = 52.0;

/// Height of a table's column header.
const HEADER_HEIGHT: f32 = 30.0;

/// Left edge of the second column, from the card's left edge.
const SECOND_COLUMN: f32 = 144.0;

/// Left edge of the third column (Backup), from the card's left edge.
const THIRD_COLUMN: f32 = 204.0;

/// The oldest MongoDB major version MongoDB Compass connects to.
const COMPASS_OLDEST_MAJOR: u32 = 7;

/// Draws the Databases card.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; buttons open dialogs.
/// * `snapshot` - running backups.
/// * `core` - for Backup.
/// * `view` - the instance.
pub fn databases_card(
    ui: &mut Ui,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    view: &InstanceView,
) {
    let name = view.instance.name.clone();
    let running = view.state == ProcessState::Running && view.busy.is_none();
    card(ui, |ui| {
        title_bar(ui, "Databases", |ui| {
            let create = PenButton::primary("+ Create database").enabled(running);
            if ui.add(create).clicked() {
                state.dialog = Some(Dialog::CreateDatabase(name.clone()));
            }
            let import = PenButton::new("Import…").enabled(running && !view.databases.is_empty());
            if ui.add(import).clicked() {
                state.dialog = Some(Dialog::ImportDatabase(name.clone(), None));
            }
        });
        column_header(
            ui,
            &[
                ("Name", 16.0),
                ("Size", SECOND_COLUMN),
                ("Backup", THIRD_COLUMN),
            ],
        );
        if !running {
            note_row(ui, "Start the instance to see its databases.");
            return;
        }
        if view.databases.is_empty() {
            note_row(ui, "No databases yet. + Create database makes one.");
            return;
        }
        for database in &view.databases {
            let rect = row(ui);
            let theme = theme();
            let painter = ui.painter();
            let middle = rect.center().y;
            painter.text(
                Pos2::new(rect.left() + 16.0, middle),
                Align2::LEFT_CENTER,
                &database.name,
                theme.mono(13.0),
                theme.ink,
            );
            painter.text(
                Pos2::new(rect.left() + SECOND_COLUMN, middle),
                Align2::LEFT_CENTER,
                format::megabytes(database.size_bytes),
                theme.body(12.0),
                theme.ink2,
            );
            let backup = match database.last_backup_ms {
                Some(at_ms) => format::month_day(at_ms),
                None => "never".to_owned(),
            };
            painter.text(
                Pos2::new(rect.left() + THIRD_COLUMN, middle),
                Align2::LEFT_CENTER,
                backup,
                theme.body(12.0),
                theme.ink2,
            );
            let backup_task = running_backup(snapshot, &name, &database.name);
            let backing_up = backup_task.is_some();
            // A first MongoDB backup gets Database Tools first; its line at the bottom of the
            // card shows that, with Cancel.
            let getting_tools = backup_task.is_some_and(is_getting_tools);
            // A backup waits for an import into the same database to end.
            let importing = running_import(snapshot, &name, &database.name);
            row_buttons(ui, rect, |ui| {
                let drop = PenButton::new("Drop")
                    .kind(ButtonKind::DangerOutline)
                    .size(ButtonSize::Row);
                if ui.add(drop).clicked() {
                    state.dialog = Some(Dialog::DropDatabase(name.clone(), database.name.clone()));
                }
                let label = if backing_up && !getting_tools {
                    "Backing up…"
                } else {
                    "Backup"
                };
                let backup = PenButton::new(label)
                    .size(ButtonSize::Row)
                    .enabled(!backing_up && !importing);
                let mut backup = ui.add(backup);
                if getting_tools {
                    backup = backup.on_disabled_hover_text(
                        "Backs up as soon as MongoDB Database Tools are in place",
                    );
                }
                if backup.clicked() {
                    core.send(Command::BackupDatabase {
                        instance: name.clone(),
                        name: database.name.clone(),
                    });
                }
                if let Some(task) = backup_task.filter(|_| !getting_tools) {
                    if task.can_cancel() {
                        cancel::link(ui, &mut state.cancelling, core, task.id, 12.0);
                    } else {
                        // The drop after the backup is the point of no return.
                        pen::text(ui, &task.step, theme.body(12.0), theme.muted);
                    }
                }
                let mut copy_env = ui.add(PenButton::new("Copy .env").size(ButtonSize::Row));
                if view.instance.engine == Engine::Mongodb {
                    let shown = connection::login_for(&view.instance, Some(&database.name), false);
                    let lines = connection::env_lines(&view.instance, &shown, &database.name);
                    let pinned =
                        state.databases.preview_env_tip.as_deref() == Some(database.name.as_str());
                    if pinned {
                        copy_env.show_tooltip_ui(|ui| env_tip(ui, &lines));
                    }
                    copy_env = copy_env.on_hover_ui(|ui| env_tip(ui, &lines));
                }
                if copy_env.clicked() {
                    let login = connection::login_for(&view.instance, Some(&database.name), true);
                    let lines = connection::env_lines(&view.instance, &login, &database.name);
                    ui.ctx().copy_text(lines);
                }
                if ui
                    .add(PenButton::new("Copy URL").size(ButtonSize::Row))
                    .clicked()
                {
                    let login = connection::login_for(&view.instance, Some(&database.name), true);
                    let url = connection::url(&view.instance, &login, Some(&database.name));
                    ui.ctx().copy_text(url);
                }
            });
        }
        for database in &view.databases {
            if let Some(task) = running_backup(snapshot, &name, &database.name)
                && is_getting_tools(task)
            {
                tools_progress(ui, core, task, &database.name, &mut state.cancelling);
            }
        }
    });
}

/// Draws the tooltip of a MongoDB database's Copy .env: what it copies, then the three lines
/// for Laravel with mongodb/laravel-mongodb (design updates AI.2).
///
/// * `ui` - the tooltip.
/// * `lines` - the lines, with the password masked.
fn env_tip(ui: &mut Ui, lines: &str) {
    let theme = theme();
    ui.spacing_mut().item_spacing.y = 2.0;
    pen::text(
        ui,
        "Copies the lines for Laravel with mongodb/laravel-mongodb:",
        theme.body(12.0),
        theme.ink2,
    );
    for line in lines.lines() {
        pen::text(ui, line, theme.mono(12.0), theme.ink);
    }
}

/// Returns whether a backup or import task is getting MongoDB Database Tools before its own
/// work.
///
/// * `task` - the task.
fn is_getting_tools(task: &Task) -> bool {
    task.step == GETTING_DATABASE_TOOLS_STEP
}

/// Draws the line at the bottom of the Databases card while a first MongoDB backup gets
/// Database Tools: a spinner, "Getting MongoDB Database Tools… 12 MB of 46 MB · then backing
/// up shop" and Cancel, at the right (design updates AI.5).
///
/// * `ui` - the card.
/// * `core` - for the cancel.
/// * `task` - the backup task.
/// * `database` - the database it backs up.
/// * `cancelling` - the tasks already asked to cancel.
fn tools_progress(
    ui: &mut Ui,
    core: &CoreHandle,
    task: &Task,
    database: &str,
    cancelling: &mut Cancelling,
) {
    let theme = theme();
    let amount = match task.total_bytes {
        Some(total) => format!(
            "{} of {}",
            format::megabytes(task.done_bytes),
            format::megabytes(total)
        ),
        None => format::megabytes(task.done_bytes),
    };
    let text = format!("{GETTING_DATABASE_TOOLS_STEP}… {amount} · then backing up");
    let rect = row(ui);
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    cancel::link(&mut right, cancelling, core, task.id, 12.0);
    right.spacing_mut().item_spacing.x = 0.0;
    pen::text(&mut right, database, theme.mono(12.0), theme.muted);
    right.add_space(4.0);
    pen::text(&mut right, text, theme.body(12.0), theme.muted);
    right.add_space(8.0);
    pen::spinner(&mut right, 14.0, theme.primary);
}

/// Returns the running backup of a database, if any.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
fn running_backup<'a>(snapshot: &'a Snapshot, instance: &str, database: &str) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Backup { instance: task_instance, database: task_database }
                if task_instance == instance && task_database == database)
    })
}

/// Returns whether an import into a database runs.
///
/// * `snapshot` - the tasks.
/// * `instance` - the instance.
/// * `database` - the database.
fn running_import(snapshot: &Snapshot, instance: &str, database: &str) -> bool {
    snapshot.tasks.iter().any(|task| {
        task.state == TaskState::Running
            && matches!(&task.kind, TaskKind::Import { instance: task_instance, database: task_database, .. }
                if task_instance == instance && task_database == database)
    })
}

/// Draws the Users card: root, the users PenDevo made, and `pendevo_admin`; on PostgreSQL
/// `postgres` and the users PenDevo made; on MongoDB with authentication on the users
/// PenDevo made and `pendevo_admin`.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; buttons open dialogs.
/// * `view` - the instance.
pub fn users_card(ui: &mut Ui, state: &mut UiState, view: &InstanceView) {
    let name = view.instance.name.clone();
    let running = view.state == ProcessState::Running && view.busy.is_none();
    card(ui, |ui| {
        title_bar(ui, "Users", |ui| {
            let create = PenButton::new("+ Create user").enabled(running);
            if ui.add(create).clicked() {
                state.dialog = Some(Dialog::CreateUser(name.clone()));
            }
        });
        column_header(ui, &[("User", 16.0), ("Access", SECOND_COLUMN)]);

        let is_postgres = view.instance.engine == Engine::Postgresql;
        if is_postgres {
            let rect = user_row(ui, SUPERUSER, "superuser · no password from this PC");
            fixed_note(ui, rect, "Used by PenDevo too");
        } else if view.instance.engine.is_mysql_family() {
            let root_access = if view.instance.root_password.is_some() {
                "all databases · password set"
            } else {
                "all databases · no password"
            };
            let rect = user_row(ui, "root", root_access);
            row_buttons(ui, rect, |ui| {
                let set = PenButton::new("Set password")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(set).clicked() {
                    state.dialog = Some(Dialog::RootPassword(name.clone()));
                }
            });
        }

        for user in &view.instance.users {
            let rect = user_row(ui, &user.name, &access_text(&user.access));
            row_buttons(ui, rect, |ui| {
                let delete = PenButton::new("Delete")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(delete).clicked() {
                    state.dialog = Some(Dialog::DeleteUser(name.clone(), user.name.clone()));
                }
                let reset = PenButton::new("Reset password")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(reset).clicked() {
                    state.dialog = Some(Dialog::ResetPassword(name.clone(), user.name.clone()));
                }
                let edit = PenButton::new("Edit access")
                    .size(ButtonSize::Row)
                    .enabled(running);
                if ui.add(edit).clicked() {
                    state.dialog = Some(Dialog::EditAccess(name.clone(), user.name.clone()));
                }
            });
        }

        if view.instance.engine.is_mysql_family() || view.instance.engine == Engine::Mongodb {
            let rect = user_row(ui, ADMIN_USER, "all · used by PenDevo itself");
            fixed_note(ui, rect, "Can't be changed");
        }
    });
}

/// Draws the Users card of a MongoDB instance with authentication off: its title says so,
/// and one line says who can connect, with Config as a link (design updates AI.3). There is
/// no + Create user.
///
/// * `ui` - the detail area.
/// * `state` - the UI state; Config opens the instance's config.
/// * `view` - the instance.
pub fn users_off_card(ui: &mut Ui, state: &mut UiState, view: &InstanceView) {
    let theme = theme();
    card(ui, |ui| {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TITLE_HEIGHT), Sense::hover());
        let painter = ui.painter();
        let title = painter.layout_no_wrap("Users".to_owned(), theme.bold(13.0), theme.ink);
        let title_width = title.size().x;
        painter.galley(
            Pos2::new(rect.left() + 16.0, rect.center().y - title.size().y / 2.0),
            title,
            theme.ink,
        );
        painter.text(
            Pos2::new(rect.left() + 16.0 + title_width + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            "· authentication off",
            theme.body(12.0),
            theme.muted,
        );
        painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            egui::Stroke::new(theme.stroke_line, theme.divider),
        );
        let mut clicked = false;
        egui::Frame::new()
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let words = "Anyone on this computer can connect without a user or password; nothing else can (it listens on 127.0.0.1 only). To give projects their own users and passwords, turn on Authentication in ";
                    for word in words.split_inclusive(' ') {
                        pen::text(ui, word, theme.body(13.0), theme.ink2);
                    }
                    if pen::link(ui, "Config", 13.0).clicked() {
                        clicked = true;
                    }
                    pen::text(ui, ".", theme.body(13.0), theme.ink2);
                });
            });
        if clicked {
            state.dialog = Some(Dialog::InstanceConfig(view.instance.name.clone()));
        }
    });
}

/// Draws a muted note at the right end of a user row that has no buttons.
///
/// * `ui` - the card.
/// * `rect` - the row.
/// * `text` - the note.
fn fixed_note(ui: &mut Ui, rect: Rect, text: &str) {
    let theme = theme();
    ui.painter().text(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Align2::RIGHT_CENTER,
        text,
        theme.body(11.0),
        theme.muted,
    );
}

/// Returns a user's access as the Users table shows it: "shop only", "shop, crm" or
/// "all databases".
///
/// * `access` - the access.
pub fn access_text(access: &Access) -> String {
    match access {
        Access::All => "all databases".to_owned(),
        Access::Databases(names) if names.is_empty() => "no databases".to_owned(),
        Access::Databases(names) if names.len() == 1 => format!("{} only", names[0]),
        Access::Databases(names) => names.join(", "),
    }
}

/// Draws a user row's name and access, and returns the row.
///
/// * `ui` - the card.
/// * `user` - the user name.
/// * `access` - the access text.
fn user_row(ui: &mut Ui, user: &str, access: &str) -> Rect {
    let theme = theme();
    let rect = row(ui);
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        user,
        theme.mono(13.0),
        theme.ink,
    );
    painter.text(
        Pos2::new(rect.left() + SECOND_COLUMN, rect.center().y),
        Align2::LEFT_CENTER,
        access,
        theme.body(12.0),
        theme.ink2,
    );
    rect
}

/// Draws the card of a Redis instance, which has no databases or users to manage, with its
/// password row when it has one.
///
/// * `ui` - the detail area.
/// * `view` - the instance.
pub fn redis_card(ui: &mut Ui, view: &InstanceView) {
    let theme = theme();
    let password = view.instance.config.password.as_ref();
    let text = if password.is_some() {
        "Redis keeps keys, not databases and users. Projects connect with the address below and this password."
    } else {
        "Redis keeps keys, not databases and users. Projects connect with the address below; there is no password. Set one in Config."
    };
    pen::card(Margin::symmetric(16, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        pen::text(ui, "Keys", theme.bold(13.0), theme.ink);
        ui.add_space(4.0);
        pen::wrapped(ui, text, theme.body(12.0), theme.ink2);
        if let Some(secret) = password {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                pen::text(ui, "Password", theme.bold(12.0), theme.ink);
                pen::text(ui, "••••••", theme.mono(12.0), theme.ink2);
                if ui
                    .add(PenButton::new("Copy").size(ButtonSize::Row))
                    .clicked()
                {
                    ui.ctx().copy_text(secret.reveal().unwrap_or_default());
                }
            });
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
    let shown = connection::login_for(instance, database.as_deref(), false);
    let shown_url = connection::url(instance, &shown, database.as_deref());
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
    pen::card(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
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
                let login = connection::login_for(instance, database.as_deref(), true);
                ui.ctx()
                    .copy_text(connection::url(instance, &login, database.as_deref()));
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
        ui.add_space(8.0);
        pen::wrapped(
            ui,
            "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where the server does not listen.",
            theme.body(12.0),
            theme.muted,
        );
    });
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

/// Draws a white card with no padding; rows reach its edges.
///
/// * `ui` - the detail area.
/// * `content` - draws the title bar and the rows.
fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    pen::card(Margin::ZERO).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        content(ui);
    });
}

/// Draws a card's title bar: the bold title and buttons on the right.
///
/// * `ui` - the card.
/// * `title` - the title.
/// * `buttons` - draws the buttons, right to left.
fn title_bar(ui: &mut Ui, title: &str, buttons: impl FnOnce(&mut Ui)) {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TITLE_HEIGHT), Sense::hover());
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        theme.bold(13.0),
        theme.ink,
    );
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    buttons(&mut right);
}

/// Draws a table's grey column header.
///
/// * `ui` - the card.
/// * `columns` - each column's title and left edge.
fn column_header(ui: &mut Ui, columns: &[(&str, f32)]) {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, HEADER_HEIGHT), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, theme.subtle);
    painter.line_segment([rect.left_top(), rect.right_top()], theme.line_stroke());
    for (title, left) in columns {
        painter.text(
            Pos2::new(rect.left() + left, rect.center().y),
            Align2::LEFT_CENTER,
            *title,
            theme.body(12.0),
            theme.muted,
        );
    }
}

/// Allocates a table row with a line above it and returns its rectangle.
///
/// * `ui` - the card.
fn row(ui: &mut Ui) -> Rect {
    let theme = theme();
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(theme.stroke_line, theme.divider),
    );
    rect
}

/// Draws a row with only a grey note.
///
/// * `ui` - the card.
/// * `text` - the note.
fn note_row(ui: &mut Ui, text: &str) {
    let theme = theme();
    let rect = row(ui);
    ui.painter().text(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme.body(12.0),
        theme.muted,
    );
}

/// Lays out a row's buttons from the right.
///
/// * `ui` - the card.
/// * `rect` - the row.
/// * `buttons` - draws the buttons, right to left.
fn row_buttons(ui: &mut Ui, rect: Rect, buttons: impl FnOnce(&mut Ui)) {
    let mut right = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(16.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 6.0;
    buttons(&mut right);
}
