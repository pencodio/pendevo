// 2.2 to 2.7: parts the database dialogs share.

//! Parts of the database dialogs (spec: 2.3 to 2.7): the instance dropdown, the password
//! field with New and Copy, the checklist of databases and the Privileges dropdown.

use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use pendevo_core::api::{Components, DatabaseInfo, InstanceView, ProcessState, Snapshot};
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::instance::Engine;
use pendevo_core::databases::secret::generate_password;

use crate::ui::dialogs::{self, FIELD_HEIGHT, Part};
use crate::ui::format;
use crate::ui::pages::databases::connection::covers;
use crate::ui::pages::project::form;
use crate::ui::pen::{self, PenButton};
use crate::ui::theme::theme;

/// Height of a checklist row.
const CHECK_ROW: f32 = 34.0;

/// Returns an instance from the snapshot.
///
/// * `snapshot` - the instances.
/// * `name` - the instance's name.
pub fn instance<'a>(snapshot: &'a Snapshot, name: &str) -> Option<&'a InstanceView> {
    snapshot
        .instances
        .iter()
        .find(|view| view.instance.name == name)
}

/// Returns an instance as the dropdowns show it: "MySQL 8.4 · :3307".
///
/// * `view` - the instance.
/// * `components` - the installed builds, for the version.
pub fn instance_choice(view: &InstanceView, components: &Components) -> String {
    format!(
        "{} · :{}",
        format::instance_label(&view.instance, components),
        view.instance.port.0
    )
}

/// Draws a dropdown of the running instances with databases (the SQL engines and MongoDB).
///
/// * `ui` - where to draw.
/// * `snapshot` - the instances.
/// * `selected` - the picked instance's name, changed on a pick.
/// * `width` - the dropdown's width.
///
/// Returns whether the pick changed.
pub fn instance_select(
    ui: &mut Ui,
    snapshot: &Snapshot,
    selected: &mut String,
    width: f32,
) -> bool {
    let views: Vec<&InstanceView> = snapshot
        .instances
        .iter()
        .filter(|view| view.instance.engine.has_databases() && view.state == ProcessState::Running)
        .collect();
    let mut names: Vec<String> = views
        .iter()
        .map(|view| view.instance.name.clone())
        .collect();
    let mut labels: Vec<String> = views
        .iter()
        .map(|view| instance_choice(view, &snapshot.components))
        .collect();
    if !names.contains(selected)
        && let Some(view) = instance(snapshot, selected)
    {
        // A stopped instance stays in the list when it was picked.
        names.push(view.instance.name.clone());
        labels.push(instance_choice(view, &snapshot.components));
    }
    let mut index = names.iter().position(|name| name == selected).unwrap_or(0);
    if form::select_sized(ui, "Instance", &mut index, &labels, width, FIELD_HEIGHT)
        && let Some(name) = names.get(index)
    {
        *selected = name.clone();
        return true;
    }
    false
}

/// Returns a new random password, or an empty one when Windows' random source fails (the
/// field then asks the user to type one).
pub fn new_password() -> String {
    generate_password().unwrap_or_default()
}

/// Draws a mono password field with New and Copy beside it.
///
/// * `ui` - where to draw.
/// * `name` - what the field holds, for screen readers.
/// * `password` - the password.
/// * `width` - the width of the field and its buttons.
///
/// Returns whether the password changed.
pub fn password_field(ui: &mut Ui, name: &str, password: &mut String, width: f32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let buttons = 52.0 + 6.0 + 58.0 + 6.0;
        if dialogs::input(ui, name, password, width - buttons, true, "").changed() {
            changed = true;
        }
        if ui.add(PenButton::new("New").min_width(52.0)).clicked() {
            *password = new_password();
            changed = true;
        }
        let copy = PenButton::new("Copy")
            .min_width(58.0)
            .enabled(!password.is_empty());
        if ui.add(copy).clicked() {
            ui.ctx().copy_text(password.clone());
        }
    });
    changed
}

/// The ticks of a database checklist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ticks {
    /// "All databases, including new ones".
    pub all: bool,
    pub databases: Vec<String>,
}

impl Ticks {
    /// Returns the ticks of an access rule.
    ///
    /// * `access` - the rule.
    pub fn of(access: &Access) -> Ticks {
        match access {
            Access::All => Ticks {
                all: true,
                databases: Vec::new(),
            },
            Access::Databases(names) => Ticks {
                all: false,
                databases: names.clone(),
            },
        }
    }

    /// Returns the access rule the ticks make.
    pub fn access(&self) -> Access {
        if self.all {
            Access::All
        } else {
            Access::Databases(self.databases.clone())
        }
    }

    /// Ticks or unticks a database.
    ///
    /// * `database` - the database.
    fn toggle(&mut self, database: &str) {
        if let Some(index) = self.databases.iter().position(|name| name == database) {
            self.databases.remove(index);
        } else {
            self.databases.push(database.to_owned());
        }
    }
}

/// Draws the checklist of databases: "All databases, including new ones", then one row per
/// database with its size. With `before` set (Edit access), each row also says "has
/// access", "will grant" or "will revoke".
///
/// * `ui` - where to draw.
/// * `databases` - the instance's databases.
/// * `ticks` - the ticks, changed on a click.
/// * `before` - the user's access before the change, or `None` for a new user.
pub fn checklist(
    ui: &mut Ui,
    databases: &[DatabaseInfo],
    ticks: &mut Ticks,
    before: Option<&Access>,
) {
    let theme = theme();
    let width = ui.available_width();
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    ui.spacing_mut().item_spacing.y = 0.0;

    let (all_rect, all_response) =
        ui.allocate_exact_size(Vec2::new(width, CHECK_ROW + 2.0), Sense::click());
    let all_response = all_response.accessible_name("All databases, including new ones");
    if all_response.clicked() {
        ticks.all = !ticks.all;
    }
    ui.painter().rect_filled(
        all_rect,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        theme.subtle,
    );
    paint_check(ui, all_rect, ticks.all, true);
    ui.painter().text(
        Pos2::new(all_rect.left() + 40.0, all_rect.center().y),
        Align2::LEFT_CENTER,
        "All databases, including new ones",
        theme.body(13.0),
        theme.ink,
    );

    for database in databases {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, CHECK_ROW), Sense::click());
        let response = response.accessible_name(&database.name);
        if response.clicked() && !ticks.all {
            ticks.toggle(&database.name);
        }
        let ticked = ticks.all || ticks.databases.contains(&database.name);
        let painter = ui.painter();
        painter.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(theme.stroke_line, theme.divider),
        );
        paint_check(ui, rect, ticked, !ticks.all);
        let name_color = if ticks.all { theme.muted } else { theme.ink };
        let painter = ui.painter();
        painter.text(
            Pos2::new(rect.left() + 40.0, rect.center().y),
            Align2::LEFT_CENTER,
            &database.name,
            theme.mono(13.0),
            name_color,
        );
        let size_x = if before.is_some() {
            rect.left() + width * 0.68
        } else {
            rect.right() - 12.0
        };
        painter.text(
            Pos2::new(size_x, rect.center().y),
            Align2::RIGHT_CENTER,
            format::megabytes(database.size_bytes),
            theme.body(12.0),
            theme.muted,
        );
        if let Some(before) = before {
            let had = covers(before, &database.name);
            let tag = match (had, ticked) {
                (true, true) => Some(("has access", None)),
                (false, true) => Some(("will grant", Some((theme.ok_tint, theme.ok)))),
                (true, false) => Some(("will revoke", Some((theme.error_box, theme.error_text)))),
                (false, false) => None,
            };
            if let Some((text, colors)) = tag {
                let galley = painter.layout_no_wrap(text.to_owned(), theme.body(11.0), theme.muted);
                let tag_rect = Rect::from_min_size(
                    Pos2::new(
                        rect.right() - 12.0 - galley.size().x - 12.0,
                        rect.center().y - 10.0,
                    ),
                    Vec2::new(galley.size().x + 12.0, 20.0),
                );
                let color = match colors {
                    Some((fill, color)) => {
                        painter.rect_filled(tag_rect, CornerRadius::same(4), fill);
                        color
                    }
                    None => theme.muted,
                };
                painter.text(
                    tag_rect.center(),
                    Align2::CENTER_CENTER,
                    text,
                    theme.body(11.0),
                    color,
                );
            }
        }
    }
    if databases.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, CHECK_ROW), Sense::hover());
        ui.painter().line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(theme.stroke_line, theme.divider),
        );
        ui.painter().text(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            "This instance has no databases yet.",
            theme.body(12.0),
            theme.muted,
        );
    }
    let bottom = ui.cursor().top();
    ui.painter().rect_stroke(
        Rect::from_min_max(Pos2::new(left, top), Pos2::new(left + width, bottom)),
        CornerRadius::same(8),
        Stroke::new(theme.stroke_line, theme.line),
        StrokeKind::Inside,
    );
}

/// Paints a checklist row's checkbox.
///
/// * `ui` - the checklist.
/// * `rect` - the row.
/// * `ticked` - whether it is ticked.
/// * `enabled` - whether it can be clicked.
fn paint_check(ui: &Ui, rect: Rect, ticked: bool, enabled: bool) {
    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 14.0 + 7.0, rect.center().y),
        Vec2::splat(14.0),
    );
    pen::paint_checkbox(ui.painter(), box_rect, ticked, enabled);
}

/// Draws the Privileges dropdown (one choice in the MVP) and its note.
///
/// * `ui` - where to draw.
/// * `engine` - the instance's engine; MongoDB users get read and write.
pub fn privileges(ui: &mut Ui, engine: Engine) {
    let theme = theme();
    let choice = if engine == Engine::Mongodb {
        "Read and write on the ticked databases"
    } else {
        "All privileges on the ticked databases"
    };
    dialogs::label(ui, "Privileges");
    let width = ui.available_width();
    let mut only = 0;
    form::select_sized(
        ui,
        "Privileges",
        &mut only,
        &[choice.to_owned()],
        width,
        FIELD_HEIGHT,
    );
    ui.add_space(6.0);
    pen::text(
        ui,
        "The one set PenDevo gives. Edit access changes the databases later.",
        theme.body(12.0),
        theme.muted,
    );
}

/// Draws a choice as a card with a radio button, a bold title and a grey description; the
/// picked one is tinted blue.
///
/// * `ui` - where to draw.
/// * `selected` - whether this choice is picked.
/// * `enabled` - whether it can be picked.
/// * `title` - the bold title.
/// * `description` - the grey text under it.
///
/// Returns whether it was clicked.
pub fn choice_card(
    ui: &mut Ui,
    selected: bool,
    enabled: bool,
    title: &str,
    description: &[(&str, Part)],
) -> bool {
    let theme = theme();
    let (fill, stroke) = if selected {
        (
            theme.primary_tint,
            Stroke::new(theme.stroke_line, theme.primary),
        )
    } else {
        (theme.surface, Stroke::new(theme.stroke_line, theme.line))
    };
    let inner = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(8)
        .inner_margin(egui::Margin {
            left: 44,
            right: 14,
            top: 12,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title_color = if enabled { theme.ink } else { theme.disabled };
            pen::text(ui, title, theme.bold(13.0), title_color);
            ui.add_space(2.0);
            dialogs::paragraph(ui, description, 12.0, theme.muted, theme.ink2);
        });
    let rect = inner.response.rect;
    let center = Pos2::new(rect.left() + 24.0, rect.top() + 12.0 + 9.0);
    let painter = ui.painter();
    let ring = if enabled { theme.ink2 } else { theme.disabled };
    if selected {
        painter.circle(center, 6.5, theme.surface, Stroke::new(1.0, theme.primary));
        painter.circle_filled(center, 3.5, theme.primary);
    } else {
        painter.circle(center, 6.5, theme.surface, Stroke::new(1.0, ring));
    }
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui
        .interact(rect, ui.scope_id().with(("choice", title)), sense)
        .accessible_name(title);
    enabled && response.clicked()
}

/// Draws the "Root password forgotten?" box with its Recover root link.
///
/// * `ui` - where to draw.
///
/// Returns whether Recover root was clicked.
pub fn recover_root_box(ui: &mut Ui) -> bool {
    let theme = theme();
    let mut clicked = false;
    egui::Frame::new()
        .fill(theme.paper)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(
                ui,
                &[
                    ("Root password forgotten? ", Part::Bold),
                    (
                        "PenDevo can reset it to empty: it restarts this instance once with a one-time init file, then deletes the file.",
                        Part::Plain,
                    ),
                ],
                12.0,
                theme.ink2,
                theme.ink2,
            );
            ui.add_space(4.0);
            if pen::link(ui, "Recover root", 12.0).clicked() {
                clicked = true;
            }
        });
    clicked
}

/// Draws a box of grey text on paper.
///
/// * `ui` - where to draw.
/// * `parts` - the text.
pub fn note(ui: &mut Ui, parts: &[(&str, Part)]) {
    let theme = theme();
    egui::Frame::new()
        .fill(theme.paper)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            dialogs::paragraph(ui, parts, 12.0, theme.ink2, theme.ink);
        });
}

/// Draws a footer message in red, for why the main button is disabled.
///
/// * `ui` - the footer.
/// * `problem` - the message, if any.
pub fn problem(ui: &mut Ui, problem: Option<&str>) {
    let theme = theme();
    if let Some(problem) = problem {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            pen::wrapped(ui, problem, theme.body(12.0), theme.error_text);
        });
    }
}

/// What was clicked in the buttons row of Create database or Create user.
pub struct CreateClicks {
    /// The create button was clicked (it is only enabled when the form is valid).
    pub create: bool,
    /// Cancel was clicked.
    pub cancel: bool,
}

/// Draws the buttons row of Create database and Create user: the create button, enabled
/// once the form is valid, Cancel, and the form's problem.
///
/// * `ui` - the buttons row.
/// * `label` - the create button's text ("Create user").
/// * `request` - the command the form makes, or its problem (empty while it says nothing).
///
/// Returns what was clicked.
pub fn create_buttons<T>(ui: &mut Ui, label: &str, request: &Result<T, String>) -> CreateClicks {
    let create = ui
        .add(PenButton::primary(label).enabled(request.is_ok()))
        .clicked();
    let cancel = ui.add(PenButton::new("Cancel")).clicked();
    let message = request.as_ref().err().filter(|message| !message.is_empty());
    problem(ui, message.map(String::as_str));
    CreateClicks { create, cancel }
}
