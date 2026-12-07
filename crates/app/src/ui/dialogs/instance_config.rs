// 2.8, 2.8b, 2.8c, 2.8d, 2.8m, 2.8s: Instance config.

//! Instance config (milestone 11): the build the instance runs (another build of the same
//! version line, while it is stopped), the few options of one database instance, each with a
//! "changed" chip and Reset, the Redis password, MongoDB's Authentication switch,
//! Meilisearch's Master key switch, and the
//! button that opens the instance's override file for everything else. Saving restarts a running instance. Remove instance…
//! at the bottom left opens Remove instance (2.9) over it.

use eframe::egui::{self, Align, CornerRadius, Layout, Margin, Pos2, Rect, Sense, Ui, Vec2};
use pendevo_core::api::{
    Command, Components, CoreHandle, InstanceView, PasswordChange, ProcessState, Snapshot,
};
use pendevo_core::databases::config::{
    InstanceConfig, MAXMEMORY_POLICIES, Persistence, validate_redis_password,
};
use pendevo_core::databases::instance::{Engine, Instance, version_line};
use pendevo_core::setting_changes::instance_changes;

use crate::app::{Dialog, UiState};
use crate::ui::dialogs::{self, FIELD_HEIGHT, Part, db_form};
use crate::ui::pages::project::form;
use crate::ui::pen::{self, PenButton, Segment};
use crate::ui::theme::theme;
use crate::ui::widgets::outside_changes::{self, Choice, OutsideChange};

/// Width of the dialog.
const WIDTH: f32 = 620.0;

/// Space between the two columns of fields.
const GAP: f32 = 16.0;

/// The draft of the dialog, as typed.
#[derive(Debug, Clone)]
pub struct Form {
    pub instance: String,
    pub engine: Engine,
    /// The build the instance runs, as picked (a build id).
    pub build: String,
    /// The build the instance ran when the dialog opened.
    pub saved_build: String,
    pub buffer_pool: String,
    pub max_allowed_packet: String,
    pub max_connections: String,
    pub sql_mode: String,
    pub maxmemory: String,
    pub policy: usize,
    pub persistence: Persistence,
    /// The Redis password as typed; starts as the stored one.
    pub password: String,
    /// The stored Redis password when the dialog opened, to tell whether it changed.
    pub stored_password: String,
    pub shared_buffers: String,
    pub work_mem: String,
    pub pg_max_connections: String,
    pub log_min_duration: String,
    /// MongoDB's authentication switch.
    pub auth: bool,
    /// The switch as saved when the dialog opened, for the warning while it is being turned on.
    pub saved_auth: bool,
    pub cache_size_gb: String,
    pub max_incoming_connections: String,
    pub slow_op_threshold_ms: String,
    /// Meilisearch's master key switch.
    pub master_key: bool,
    /// The switch as saved when the dialog opened, for the warning while it is being turned on.
    pub saved_master_key: bool,
    pub max_indexing_memory: String,
    pub max_indexing_threads: String,
    /// Options changed outside the dialog while it has unsaved edits (2.8d).
    pub outside_changes: Vec<OutsideChange>,
    /// The instance as it was when the dialog opened, after Keep my edits and after Load the
    /// new values; a change of the real instance is a change made elsewhere (roadmap 22.12).
    pub baseline: Instance,
}

impl Form {
    /// Fills the draft from the instance's saved config.
    ///
    /// * `view` - the instance.
    pub fn new(view: &InstanceView) -> Form {
        Form::from_instance(&view.instance)
    }

    /// Fills the draft from an instance.
    ///
    /// * `instance` - the instance as saved.
    fn from_instance(instance: &Instance) -> Form {
        let config = &instance.config;
        let stored_password = match &config.password {
            Some(secret) => secret.reveal().unwrap_or_default(),
            None => String::new(),
        };
        let policy = MAXMEMORY_POLICIES
            .iter()
            .position(|name| *name == config.maxmemory_policy)
            .unwrap_or(0);
        Form {
            instance: instance.name.clone(),
            engine: instance.engine,
            build: instance.version.clone(),
            saved_build: instance.version.clone(),
            buffer_pool: config.innodb_buffer_pool_size.clone(),
            max_allowed_packet: config.max_allowed_packet.clone(),
            max_connections: config.max_connections.to_string(),
            sql_mode: config.sql_mode.clone(),
            maxmemory: config.maxmemory.clone(),
            policy,
            persistence: config.persistence,
            password: stored_password.clone(),
            stored_password,
            shared_buffers: config.shared_buffers.clone(),
            work_mem: config.work_mem.clone(),
            pg_max_connections: config.pg_max_connections.to_string(),
            log_min_duration: config.log_min_duration_statement.to_string(),
            auth: config.auth,
            saved_auth: config.auth,
            cache_size_gb: config.cache_size_gb.clone(),
            max_incoming_connections: config.max_incoming_connections.to_string(),
            slow_op_threshold_ms: config.slow_op_threshold_ms.to_string(),
            master_key: config.master_key,
            saved_master_key: config.master_key,
            max_indexing_memory: config.max_indexing_memory.clone(),
            max_indexing_threads: config.max_indexing_threads.clone(),
            outside_changes: Vec::new(),
            baseline: instance.clone(),
        }
    }

    /// Returns whether a value of the dialog differs from another draft's.
    ///
    /// * `other` - the other draft.
    fn differs_from(&self, other: &Form) -> bool {
        self.build != other.build
            || self.buffer_pool != other.buffer_pool
            || self.max_allowed_packet != other.max_allowed_packet
            || self.max_connections != other.max_connections
            || self.sql_mode != other.sql_mode
            || self.maxmemory != other.maxmemory
            || self.policy != other.policy
            || self.persistence != other.persistence
            || self.password != other.password
            || self.shared_buffers != other.shared_buffers
            || self.work_mem != other.work_mem
            || self.pg_max_connections != other.pg_max_connections
            || self.log_min_duration != other.log_min_duration
            || self.auth != other.auth
            || self.cache_size_gb != other.cache_size_gb
            || self.max_incoming_connections != other.max_incoming_connections
            || self.slow_op_threshold_ms != other.slow_op_threshold_ms
            || self.master_key != other.master_key
            || self.max_indexing_memory != other.max_indexing_memory
            || self.max_indexing_threads != other.max_indexing_threads
    }

    /// Returns whether the draft differs from the dialog's starting copy, which lights Save.
    pub fn is_dirty(&self) -> bool {
        self.differs_from(&Form::from_instance(&self.baseline))
    }

    /// Compares the real instance with the dialog's starting copy: with no unsaved edits the
    /// dialog simply takes the new values; with unsaved edits the band lists what changed
    /// elsewhere (roadmap 22.12).
    ///
    /// * `real` - the instance as saved now.
    /// * `components` - the installed builds, to name a build by its version.
    pub fn follow(&mut self, real: &Instance, components: &Components) {
        let changes = instance_changes(&self.baseline, real, components);
        if changes.is_empty() {
            self.baseline = real.clone();
            self.outside_changes.clear();
        } else if self.is_dirty() {
            self.outside_changes = changes;
        } else {
            *self = Form::from_instance(real);
        }
    }

    /// Keep my edits: the band goes and the real instance becomes the starting copy, so the
    /// "changed" chips and Save compare the draft with what is saved now.
    ///
    /// * `real` - the instance as saved now.
    pub fn keep_my_edits(&mut self, real: &Instance) {
        let fresh = Form::from_instance(real);
        self.saved_build = fresh.saved_build;
        self.stored_password = fresh.stored_password;
        self.saved_auth = fresh.saved_auth;
        self.saved_master_key = fresh.saved_master_key;
        self.baseline = real.clone();
        self.outside_changes.clear();
    }

    /// Returns the config the draft makes, or why it cannot be saved.
    fn config(&self) -> Result<InstanceConfig, String> {
        let defaults = InstanceConfig::default();
        let mut max_connections = defaults.max_connections;
        let mut pg_max_connections = defaults.pg_max_connections;
        let mut log_min_duration_statement = defaults.log_min_duration_statement;
        let mut max_incoming_connections = defaults.max_incoming_connections;
        let mut slow_op_threshold_ms = defaults.slow_op_threshold_ms;
        match self.engine {
            Engine::Mysql | Engine::Mariadb => {
                let Ok(number) = self.max_connections.trim().parse::<u32>() else {
                    return Err("max_connections is a whole number, such as 151.".to_owned());
                };
                max_connections = number;
            }
            Engine::Postgresql => {
                let Ok(number) = self.pg_max_connections.trim().parse::<u32>() else {
                    return Err("max_connections is a whole number, such as 100.".to_owned());
                };
                pg_max_connections = number;
                let Ok(milliseconds) = self.log_min_duration.trim().parse::<i32>() else {
                    return Err(
                        "log_min_duration_statement is -1 (off) or a number of milliseconds."
                            .to_owned(),
                    );
                };
                log_min_duration_statement = milliseconds;
            }
            Engine::Mongodb => {
                let Ok(number) = self.max_incoming_connections.trim().parse::<u32>() else {
                    return Err(
                        "maxIncomingConnections is a whole number, such as 65536.".to_owned()
                    );
                };
                max_incoming_connections = number;
                let Ok(milliseconds) = self.slow_op_threshold_ms.trim().parse::<u32>() else {
                    return Err(
                        "slowOpThresholdMs is a number of milliseconds, such as 100.".to_owned(),
                    );
                };
                slow_op_threshold_ms = milliseconds;
            }
            Engine::Redis | Engine::Meilisearch => {}
        }
        let config = InstanceConfig {
            innodb_buffer_pool_size: self.buffer_pool.trim().to_owned(),
            sql_mode: self.sql_mode.trim().to_owned(),
            max_allowed_packet: self.max_allowed_packet.trim().to_owned(),
            max_connections,
            maxmemory: self.maxmemory.trim().to_owned(),
            maxmemory_policy: MAXMEMORY_POLICIES
                .get(self.policy)
                .copied()
                .unwrap_or("noeviction")
                .to_owned(),
            persistence: self.persistence,
            password: None,
            shared_buffers: self.shared_buffers.trim().to_owned(),
            work_mem: self.work_mem.trim().to_owned(),
            pg_max_connections,
            log_min_duration_statement,
            auth: self.auth,
            cache_size_gb: self.cache_size_gb.trim().to_owned(),
            max_incoming_connections,
            slow_op_threshold_ms,
            master_key: self.master_key,
            // The engine keeps the key it made and the one-time switch-on; the dialog never
            // sees them.
            master_key_update_done: true,
            master_key_secret: None,
            max_indexing_memory: self.max_indexing_memory.trim().to_owned(),
            max_indexing_threads: self.max_indexing_threads.trim().to_owned(),
        };
        config.validate(self.engine)?;
        Ok(config)
    }

    /// Returns the command that saves the draft, or why it cannot be saved.
    fn request(&self) -> Result<Command, String> {
        let config = self.config()?;
        let password = if self.engine != Engine::Redis || self.password == self.stored_password {
            PasswordChange::Keep
        } else if self.password.is_empty() {
            PasswordChange::Clear
        } else {
            validate_redis_password(&self.password)?;
            PasswordChange::Set(self.password.clone())
        };
        let build = (self.build != self.saved_build).then(|| self.build.clone());
        Ok(Command::SetInstanceConfig {
            instance: self.instance.clone(),
            config,
            password,
            build,
        })
    }
}

/// Draws Instance config.
///
/// * `ctx` - the egui context.
/// * `page` - the page area.
/// * `state` - the UI state with the form.
/// * `snapshot` - the instances.
/// * `core` - for sending the command.
/// * `instance` - the instance.
pub fn show(
    ctx: &egui::Context,
    page: Rect,
    state: &mut UiState,
    snapshot: &Snapshot,
    core: &CoreHandle,
    instance: &str,
) {
    let Some(view) = db_form::instance(snapshot, instance) else {
        dialogs::close(state);
        return;
    };
    let mut form = match state.dialogs.instance_config.take() {
        Some(form) if form.instance == instance => form,
        _ => Form::new(view),
    };
    form.follow(&view.instance, &snapshot.components);
    let request = form.request();
    let dirty = form.is_dirty();
    let running = matches!(view.state, ProcessState::Running | ProcessState::Starting);
    let busy = view.busy.is_some();
    let builds = builds(snapshot, view, running || busy);
    let instance_label = crate::ui::format::instance_label(&view.instance, &snapshot.components);
    let override_name = view
        .override_file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut save = false;
    let mut cancel = false;
    let mut open_override = false;
    let mut remove = false;
    let mut band_choice = None;
    let closed = dialogs::frame(
        ctx,
        page,
        "instance-config",
        "Instance config",
        WIDTH,
        &mut form,
        |ui, form| {
            if !form.outside_changes.is_empty() {
                band_choice = outside_changes::show(ui, &form.outside_changes);
                ui.add_space(14.0);
            }
            if body(ui, form, &builds, &instance_label, &override_name) {
                open_override = true;
            }
        },
        |ui, _| {
            let label = if running { "Save and restart" } else { "Save" };
            if ui
                .add(PenButton::primary(label).enabled(request.is_ok() && dirty && !busy))
                .clicked()
            {
                save = true;
            }
            if ui.add(PenButton::new("Cancel")).clicked() {
                cancel = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 24.0;
                if remove_link(ui).clicked() {
                    remove = true;
                }
                match &request {
                    Err(problem) => db_form::problem(ui, Some(problem)),
                    Ok(_) => {
                        let note = if running {
                            "Saving restarts this instance."
                        } else {
                            "Used on the next start."
                        };
                        pen::text(ui, note, theme().body(12.0), theme().muted);
                    }
                }
            });
        },
    );
    match band_choice {
        Some(Choice::KeepMyEdits) => form.keep_my_edits(&view.instance),
        Some(Choice::LoadTheNewValues) => form = Form::new(view),
        None => {}
    }
    if open_override {
        core.send(Command::OpenInstanceOverride(instance.to_owned()));
    }
    if remove {
        // Config stays below with its form, and comes back on Cancel.
        state.dialogs.instance_config = Some(form);
        dialogs::open_over(state, Dialog::RemoveInstance(instance.to_owned()));
        return;
    }
    if save && let Ok(command) = request {
        core.send(command);
        dialogs::close(state);
        return;
    }
    if closed || cancel {
        dialogs::close(state);
        return;
    }
    state.dialogs.instance_config = Some(form);
}

/// Draws the red "Remove instance…" link of the footer.
///
/// * `ui` - the footer's left part.
///
/// Returns the link's response.
fn remove_link(ui: &mut Ui) -> egui::Response {
    let theme = theme();
    let galley = ui.painter().layout_no_wrap(
        "Remove instance…".to_owned(),
        theme.body(13.0),
        theme.error_text,
    );
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    if response.hovered() {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.bottom()),
                egui::pos2(rect.right(), rect.bottom()),
            ],
            egui::Stroke::new(1.0, theme.error_text),
        );
    }
    ui.painter().galley(rect.min, galley, theme.error_text);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .accessible_name("Remove instance…")
}

/// The builds the Build field offers, and the note next to it.
struct Builds {
    /// The build ids, in the order of `labels`.
    values: Vec<String>,
    labels: Vec<form::BuildChoice>,
    /// The note next to the dropdown.
    note: String,
    /// The note is a problem (the build is missing), shown in red.
    problem: bool,
    /// The instance runs or is busy: the build cannot change now.
    locked: bool,
}

/// Lists the builds an instance may run: the usable builds of its engine in the same version
/// line, with its own build added when it is missing.
///
/// * `snapshot` - the installed builds.
/// * `view` - the instance.
/// * `locked` - the instance runs or is busy.
fn builds(snapshot: &Snapshot, view: &InstanceView, locked: bool) -> Builds {
    let components = &snapshot.components;
    let instance = &view.instance;
    let kind = instance.engine.component();
    let engine = instance.engine.display_name();
    let current = &instance.version;
    let version = components.version_of(kind, current);
    // A build id that nothing remembers has no known version, so no line to keep to.
    let line = (version != *current || !pendevo_core::builds::resolve::is_build_id(kind, current))
        .then(|| version_line(instance.engine, &version));
    let current_build = components.build(kind, current);
    let mut values = Vec::new();
    let mut labels = Vec::new();
    for build in components.usable_builds(kind) {
        if line
            .as_ref()
            .is_some_and(|line| version_line(instance.engine, &build.version) != *line)
        {
            continue;
        }
        // The instance's own build keeps its pin (an older instance pins a version), so
        // opening the dialog changes nothing.
        let is_current = current_build.is_some_and(|found| std::ptr::eq(found, build));
        if is_current {
            values.push(current.clone());
        } else {
            values.push(crate::ui::format::build_pin(build));
        }
        labels.push(form::BuildChoice::of_build(build));
    }
    let missing = !values.iter().any(|value| value == current);
    if missing {
        let pinned = components.pinned_build(kind, current);
        let title = match pinned {
            Some(pinned) if !pinned.folder.is_empty() => pinned.folder.clone(),
            _ => version.clone(),
        };
        values.insert(0, current.clone());
        labels.insert(
            0,
            form::BuildChoice::plain(&title).with_note(&format!("{version} · missing")),
        );
    }
    let line_text = line.unwrap_or_default();
    let (note, problem) = if missing {
        (
            format!(
                "{engine} {version} is not in the bin folder. Install it in Components, or choose another {engine} {line_text} build."
            ),
            true,
        )
    } else if locked && instance.engine == Engine::Meilisearch {
        (
            format!(
                "Stop {} to change its build ({line_text} builds only).",
                instance.name
            ),
            false,
        )
    } else if locked {
        (
            format!("Stop {} to change its build.", instance.name),
            false,
        )
    } else {
        (
            format!("Only {engine} {line_text} builds can open this instance's data."),
            false,
        )
    };
    Builds {
        values,
        labels,
        note,
        problem,
        locked,
    }
}

/// Draws the Build field: the build the instance runs and the note next to it.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `builds` - the builds offered.
fn build_field(ui: &mut Ui, form: &mut Form, builds: &Builds) {
    let theme = theme();
    let column = ((ui.available_width() - GAP) / 2.0).floor();
    if cell_header(ui, "Build", form.build != form.saved_build, "", column) {
        form.build = form.saved_build.clone();
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let mut selected = builds
            .values
            .iter()
            .position(|value| *value == form.build)
            .unwrap_or(0);
        ui.add_enabled_ui(!builds.locked, |ui| {
            if form::build_select(
                ui,
                "Build",
                &mut selected,
                &builds.labels,
                column,
                FIELD_HEIGHT,
            ) && let Some(value) = builds.values.get(selected)
            {
                form.build = value.clone();
            }
        });
        ui.allocate_ui_with_layout(
            Vec2::new(column, FIELD_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                let color = if builds.problem {
                    theme.error_text
                } else {
                    theme.muted
                };
                pen::wrapped(ui, &builds.note, theme.body(12.0), color);
            },
        );
    });
}

/// Draws the instance line, the Build field, the fields of its engine and the override box.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `builds` - the builds the Build field offers.
/// * `instance_label` - the instance, "MySQL 8.4".
/// * `override_name` - the override file's name.
///
/// Returns whether the override button was clicked.
fn body(
    ui: &mut Ui,
    form: &mut Form,
    builds: &Builds,
    instance_label: &str,
    override_name: &str,
) -> bool {
    let theme = theme();
    let on = format!(" on {instance_label}");
    dialogs::paragraph(
        ui,
        &[
            ("Instance ", Part::Plain),
            (form.instance.as_str(), Part::Bold),
            (on.as_str(), Part::Plain),
        ],
        13.0,
        theme.ink,
        theme.ink,
    );
    ui.add_space(14.0);
    build_field(ui, form, builds);
    ui.add_space(12.0);
    match form.engine {
        Engine::Mysql | Engine::Mariadb => sql_fields(ui, form),
        Engine::Redis => redis_fields(ui, form),
        Engine::Postgresql => postgres_fields(ui, form),
        Engine::Mongodb => mongodb_fields(ui, form),
        Engine::Meilisearch => meilisearch_fields(ui, form),
    }
    ui.add_space(16.0);
    override_box(ui, override_name, form.engine)
}

/// Draws the MySQL and MariaDB fields.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
fn sql_fields(ui: &mut Ui, form: &mut Form) {
    let defaults = InstanceConfig::default();
    let column = ((ui.available_width() - GAP) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "innodb_buffer_pool_size",
            &mut form.buffer_pool,
            &defaults.innodb_buffer_pool_size,
            column,
            "",
        );
        text_cell(
            ui,
            "max_allowed_packet",
            &mut form.max_allowed_packet,
            &defaults.max_allowed_packet,
            column,
            "",
        );
    });
    ui.add_space(12.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "max_connections",
            &mut form.max_connections,
            &defaults.max_connections.to_string(),
            column,
            "",
        );
        text_cell(
            ui,
            "sql_mode",
            &mut form.sql_mode,
            "",
            column,
            "Server default",
        );
    });
}

/// Draws the PostgreSQL fields.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
fn postgres_fields(ui: &mut Ui, form: &mut Form) {
    let defaults = InstanceConfig::default();
    let column = ((ui.available_width() - GAP) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "shared_buffers",
            &mut form.shared_buffers,
            &defaults.shared_buffers,
            column,
            "",
        );
        text_cell(
            ui,
            "work_mem",
            &mut form.work_mem,
            &defaults.work_mem,
            column,
            "",
        );
    });
    ui.add_space(12.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "max_connections",
            &mut form.pg_max_connections,
            &defaults.pg_max_connections.to_string(),
            column,
            "",
        );
        text_cell(
            ui,
            "log_min_duration_statement",
            &mut form.log_min_duration,
            &defaults.log_min_duration_statement.to_string(),
            column,
            "-1 = off",
        );
    });
    ui.add_space(6.0);
    let theme = theme();
    pen::wrapped(
        ui,
        "Sizes take kB, MB or GB. log_min_duration_statement logs statements slower than this many milliseconds; -1 logs none.",
        theme.body(12.0),
        theme.muted,
    );
}

/// Draws the MongoDB fields (2.8m): the Authentication switch, then cacheSizeGB,
/// maxIncomingConnections and slowOpThresholdMs.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
fn mongodb_fields(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let defaults = InstanceConfig::default();
    authentication(ui, form, defaults.auth);
    ui.add_space(12.0);
    let column = ((ui.available_width() - GAP) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "cacheSizeGB",
            &mut form.cache_size_gb,
            &defaults.cache_size_gb,
            column,
            "MongoDB picks",
        );
        text_cell(
            ui,
            "maxIncomingConnections",
            &mut form.max_incoming_connections,
            &defaults.max_incoming_connections.to_string(),
            column,
            "",
        );
    });
    ui.add_space(12.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "slowOpThresholdMs",
            &mut form.slow_op_threshold_ms,
            &defaults.slow_op_threshold_ms.to_string(),
            column,
            "",
        );
        // The note sits at the bottom of the row, beside the field.
        ui.allocate_ui_with_layout(
            Vec2::new(column, 20.0 + 4.0 + FIELD_HEIGHT),
            Layout::bottom_up(Align::Min),
            |ui| {
                pen::wrapped(
                    ui,
                    "cacheSizeGB is the WiredTiger cache in GB (such as 0.5); empty lets MongoDB pick. Slower operations than slowOpThresholdMs are logged.",
                    theme.body(12.0),
                    theme.muted,
                );
            },
        );
    });
}

/// Draws MongoDB's Authentication switch with its text, the "changed" chip and Reset, and
/// the amber warning while it is being turned on.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
/// * `default` - the switch's default (off).
fn authentication(ui: &mut Ui, form: &mut Form, default: bool) {
    let theme = theme();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if switch(ui, form.auth, "Authentication").clicked() {
            form.auth = !form.auth;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(width, 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    pen::text(ui, "Authentication", theme.bold(13.0), theme.ink);
                    if form.auth != default {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if pen::link(ui, "Reset", 12.0).clicked() {
                                form.auth = default;
                            }
                            form::changed_chip(ui);
                        });
                    }
                },
            );
            pen::wrapped(
                ui,
                "When on, projects connect with a user and password. PenDevo adds its own admin user.",
                theme.body(12.0),
                theme.muted,
            );
            if form.auth && !form.saved_auth {
                pen::wrapped(
                    ui,
                    "Projects that connect without a user stop working; create users in Databases after saving.",
                    theme.body(12.0),
                    theme.warn_text,
                );
            }
        });
    });
}

/// Draws the Meilisearch fields (2.8s): the Master key switch, then max_indexing_memory and
/// max_indexing_threads with the note under them.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
fn meilisearch_fields(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let defaults = InstanceConfig::default();
    switch_row(
        ui,
        &mut form.master_key,
        defaults.master_key,
        SwitchText {
            title: "Master key",
            text: "On by default. When on, every request needs the key, the dashboard's too. PenDevo makes a random key; copy it from the instance page.",
            warning: (!form.saved_master_key)
                .then_some("Projects without the key stop working; Copy .env again after saving."),
        },
    );
    ui.add_space(12.0);
    let column = ((ui.available_width() - GAP) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        meilisearch_cell(
            ui,
            "max_indexing_memory",
            &mut form.max_indexing_memory,
            "default: two thirds of the RAM",
            column,
            "two thirds of the RAM",
        );
        meilisearch_cell(
            ui,
            "max_indexing_threads",
            &mut form.max_indexing_threads,
            "default: half the cores",
            column,
            "half the cores",
        );
    });
    ui.add_space(6.0);
    pen::wrapped(
        ui,
        "The most memory and CPU threads Meilisearch uses while it indexes, such as 2 GiB or 512 MiB. Empty lets Meilisearch pick (about two thirds of the RAM, half the cores).",
        theme.body(12.0),
        theme.muted,
    );
}

/// Draws one Meilisearch field in the mono font: empty is Meilisearch's own default.
///
/// * `ui` - the row.
/// * `name` - the `config.toml` key.
/// * `text` - the value as typed.
/// * `default` - the text shown while the field is empty, such as "default: half the cores".
/// * `width` - the column width.
/// * `hint` - grey text while the field is empty.
fn meilisearch_cell(
    ui: &mut Ui,
    name: &str,
    text: &mut String,
    default: &str,
    width: f32,
    hint: &str,
) {
    ui.vertical(|ui| {
        ui.set_width(width);
        if cell_header(ui, name, !text.trim().is_empty(), default, width) {
            text.clear();
        }
        dialogs::input(ui, name, text, width, true, hint);
    });
}

/// The words beside a switch.
struct SwitchText {
    title: &'static str,
    text: &'static str,
    /// The amber line while the switch is being turned on, if any.
    warning: Option<&'static str>,
}

/// Draws a switch with its title, text, the "changed" chip and Reset, and an amber warning
/// while it is on and was saved off.
///
/// * `ui` - the dialog body.
/// * `on` - the switch.
/// * `default` - the switch's default.
/// * `words` - the title, the text and the warning.
fn switch_row(ui: &mut Ui, on: &mut bool, default: bool, words: SwitchText) {
    let theme = theme();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if switch(ui, *on, words.title).clicked() {
            *on = !*on;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(width, 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    pen::text(ui, words.title, theme.bold(13.0), theme.ink);
                    if *on != default {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if pen::link(ui, "Reset", 12.0).clicked() {
                                *on = default;
                            }
                            form::changed_chip(ui);
                        });
                    }
                },
            );
            pen::wrapped(ui, words.text, theme.body(12.0), theme.muted);
            if *on && let Some(warning) = words.warning {
                ui.add_space(4.0);
                pen::wrapped(ui, warning, theme.body(12.0), theme.warn_text);
            }
        });
    });
}

/// Draws a 36 × 20 switch. Returns its response; a click means "toggle".
///
/// * `ui` - where to draw.
/// * `on` - whether it is on.
/// * `name` - the switch's name for screen readers.
fn switch(ui: &mut Ui, on: bool, name: &str) -> egui::Response {
    let theme = theme();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    let painter = ui.painter();
    let fill = if on { theme.primary } else { theme.control };
    painter.rect_filled(rect, CornerRadius::same(10), fill);
    let knob_x = if on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    painter.circle_filled(Pos2::new(knob_x, rect.center().y), 8.0, theme.surface);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .accessible_name(name)
}

/// Draws the Redis fields.
///
/// * `ui` - the dialog body.
/// * `form` - the form.
fn redis_fields(ui: &mut Ui, form: &mut Form) {
    let theme = theme();
    let defaults = InstanceConfig::default();
    let column = ((ui.available_width() - GAP) / 2.0).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        text_cell(
            ui,
            "maxmemory",
            &mut form.maxmemory,
            &defaults.maxmemory,
            column,
            "0 = no limit",
        );
        ui.vertical(|ui| {
            ui.set_width(column);
            let default_policy = 0;
            if cell_header(
                ui,
                "maxmemory-policy",
                form.policy != default_policy,
                "default noeviction",
                column,
            ) {
                form.policy = default_policy;
            }
            let choices: Vec<String> = MAXMEMORY_POLICIES
                .iter()
                .map(|name| (*name).to_owned())
                .collect();
            form::select_sized(
                ui,
                "maxmemory-policy",
                &mut form.policy,
                &choices,
                column,
                FIELD_HEIGHT,
            );
        });
    });
    ui.add_space(12.0);
    let width = ui.available_width();
    let persistence_changed = form.persistence != defaults.persistence;
    if cell_header(
        ui,
        "Persistence",
        persistence_changed,
        "default RDB snapshots",
        width,
    ) {
        form.persistence = defaults.persistence;
    }
    let choices = [Persistence::Rdb, Persistence::Aof, Persistence::Off];
    let segments = [
        Segment::new(Persistence::Rdb.label()),
        Segment::new(Persistence::Aof.label()),
        Segment::new(Persistence::Off.label()),
    ];
    let mut selected = choices
        .iter()
        .position(|choice| *choice == form.persistence)
        .unwrap_or(0);
    if pen::segmented(ui, &mut selected, &segments, FIELD_HEIGHT, 13.0) {
        form.persistence = choices[selected];
    }
    ui.add_space(6.0);
    let hint = match form.persistence {
        Persistence::Rdb => "Saves dump.rdb now and then and when the instance stops.",
        Persistence::Aof => {
            "Writes every change to the append-only file; slower, loses almost nothing."
        }
        Persistence::Off => "Keeps nothing on disk: the keys are gone after a stop.",
    };
    pen::text(ui, hint, theme.body(12.0), theme.muted);
    ui.add_space(12.0);
    let password_changed = !form.password.is_empty();
    if cell_header(ui, "Password", password_changed, "default none", width) {
        form.password.clear();
    }
    db_form::password_field(ui, "Password", &mut form.password, width);
    ui.add_space(6.0);
    dialogs::paragraph(
        ui,
        &[
            (
                "Empty means no password. Projects that use this instance need it in their config, as ",
                Part::Plain,
            ),
            ("REDIS_PASSWORD", Part::Code),
            (".", Part::Plain),
        ],
        12.0,
        theme.muted,
        theme.ink2,
    );
}

/// Draws one text field with its header.
///
/// * `ui` - the row.
/// * `name` - the option name.
/// * `text` - the value as typed.
/// * `default` - PenDevo's value; empty means the server's own default.
/// * `width` - the column width.
/// * `hint` - grey text while the field is empty.
fn text_cell(ui: &mut Ui, name: &str, text: &mut String, default: &str, width: f32, hint: &str) {
    ui.vertical(|ui| {
        ui.set_width(width);
        let changed = text.trim() != default;
        let shown_default = if default.is_empty() {
            "server default".to_owned()
        } else {
            format!("default {default}")
        };
        if cell_header(ui, name, changed, &shown_default, width) {
            *text = default.to_owned();
        }
        dialogs::input(ui, name, text, width, true, hint);
    });
}

/// Draws a field's name, and on the right either the "changed" chip with Reset or the
/// default value.
///
/// * `ui` - the column.
/// * `name` - the option name.
/// * `changed` - whether the value differs from PenDevo's default.
/// * `default` - the text shown while the value is unchanged, such as "default 64M".
/// * `width` - the column width.
///
/// Returns whether Reset was clicked.
fn cell_header(ui: &mut Ui, name: &str, changed: bool, default: &str, width: f32) -> bool {
    let theme = theme();
    let mut reset = false;
    ui.allocate_ui_with_layout(
        Vec2::new(width, 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            pen::text(ui, name, theme.body(13.0), theme.ink);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if changed {
                    if pen::link(ui, "Reset", 12.0).clicked() {
                        reset = true;
                    }
                    form::changed_chip(ui);
                } else {
                    pen::text(ui, default, theme.body(12.0), theme.disabled);
                }
            });
        },
    );
    ui.add_space(4.0);
    reset
}

/// Draws the box about the override file, with the button that opens it.
///
/// * `ui` - the dialog body.
/// * `override_name` - the file's name.
/// * `engine` - the engine; MongoDB merges the file into `mongod.cfg` instead of reading it.
///
/// Returns whether the button was clicked.
fn override_box(ui: &mut Ui, override_name: &str, engine: Engine) -> bool {
    let theme = theme();
    let mut clicked = false;
    pen::card(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let parts: Vec<(&str, Part)> = if engine == Engine::Meilisearch {
            vec![
                ("Every other option goes in ", Part::Plain),
                (override_name, Part::Code),
                (". PenDevo merges it into ", Part::Plain),
                ("config.toml", Part::Code),
                (
                    " on every start and never changes it; the address, data and dump folders, environment, master key and logs stay PenDevo's.",
                    Part::Plain,
                ),
            ]
        } else if engine == Engine::Mongodb {
            vec![
                ("Every other option goes in ", Part::Plain),
                (override_name, Part::Code),
                (". PenDevo merges it into ", Part::Plain),
                ("mongod.cfg", Part::Code),
                (
                    " on every start and never changes it; the port, listen address, data folder and logs stay PenDevo's.",
                    Part::Plain,
                ),
            ]
        } else {
            vec![
                ("Every other option goes in ", Part::Plain),
                (override_name, Part::Code),
                (
                    ". PenDevo reads it after these fields on every start and never changes it; the port, data folder and logs stay PenDevo's.",
                    Part::Plain,
                ),
            ]
        };
        dialogs::paragraph(
            ui,
            &parts,
            12.0,
            theme.ink2,
            theme.ink,
        );
        ui.add_space(10.0);
        let label = format!("Open {override_name}");
        if ui.add(PenButton::new(&label)).clicked() {
            clicked = true;
        }
    });
    clicked
}

#[cfg(test)]
mod outside_change_tests {
    use super::*;

    /// MySQL 8.4 of the fixtures and the installed builds.
    fn mysql() -> (Instance, Components) {
        let snapshot = crate::dev::fixtures::snapshot("2.8");
        let view = snapshot
            .instances
            .iter()
            .find(|view| view.instance.name == "mysql-8.4")
            .unwrap();
        (view.instance.clone(), snapshot.components.clone())
    }

    #[test]
    fn without_edits_the_dialog_just_shows_the_new_values() {
        let (instance, components) = mysql();
        let mut form = Form::from_instance(&instance);
        let mut real = instance;
        real.config.max_allowed_packet = "256M".to_owned();
        form.follow(&real, &components);
        assert!(form.outside_changes.is_empty());
        assert_eq!(form.max_allowed_packet, "256M");
    }

    #[test]
    fn with_an_edit_the_band_lists_the_change_until_a_choice() {
        let (instance, components) = mysql();
        let mut form = Form::from_instance(&instance);
        form.max_connections = "500".to_owned();
        let mut real = instance.clone();
        real.config.max_allowed_packet = "256M".to_owned();
        form.follow(&real, &components);
        assert_eq!(form.outside_changes.len(), 1);
        assert_eq!(form.outside_changes[0].setting, "max_allowed_packet");

        form.keep_my_edits(&real);
        form.follow(&real, &components);
        assert!(form.outside_changes.is_empty());
        assert_eq!(form.max_connections, "500");
        assert_eq!(form.max_allowed_packet, instance.config.max_allowed_packet);
    }

    #[test]
    fn save_is_lit_only_by_edits_against_the_starting_copy() {
        let (instance, components) = mysql();
        let mut form = Form::from_instance(&instance);
        assert!(!form.is_dirty(), "a dialog just opened");
        form.max_connections = "500".to_owned();
        assert!(form.is_dirty());

        let mut real = instance;
        real.config.max_allowed_packet = "256M".to_owned();
        form.follow(&real, &components);
        form.keep_my_edits(&real);
        assert!(
            form.is_dirty(),
            "the kept edit still differs from what is saved"
        );

        let loaded = Form::from_instance(&real);
        assert!(
            !loaded.is_dirty(),
            "Load the new values leaves nothing to save"
        );
    }
}
