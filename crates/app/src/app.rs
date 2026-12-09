// Every screen: the Page enum, routing between pages, dialogs and keyboard shortcuts.

//! The app: which page is shown, the dialogs, and the per-session UI state (spec: UI rules 8
//! and 19). Everything about services comes from the core's snapshot; this file keeps only
//! what the user is looking at.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, CentralPanel, Frame, Key, KeyboardShortcut, Margin, Modifiers, Panel};
use pendevo_core::api::{Command, CoreHandle, Snapshot};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::project::ProjectId;
use pendevo_core::settings::CloseAction;

use crate::ui;
use crate::ui::dialogs::DialogForms;
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::notifications::ToastState;
use crate::ui::pages::databases::DatabasesState;
use crate::ui::pages::project::ProjectPageState;
use crate::ui::pages::projects::ProjectsState;
use crate::ui::pages::projects::list::search_id;
use crate::ui::pages::settings::SettingsState;
use crate::ui::theme::theme;

/// How long the Loading state shows only its placeholders before the status line and its bar
/// appear (design updates W).
const LOADING_QUIET: Duration = Duration::from_millis(300);

/// The tabs of the project page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectTab {
    Logs,
    General,
    Runtime,
    Php,
    Node,
    Environment,
    Proxy,
    Behaviour,
}

/// The page shown right of the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Projects,
    Project(ProjectId, ProjectTab),
    Databases,
    Services,
    Components,
    /// The builds the user's own terminals find (5.1).
    TerminalPath,
    Settings,
}

/// The sidebar items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavItem {
    Projects,
    Databases,
    Services,
    Components,
    TerminalPath,
    Settings,
}

impl NavItem {
    /// Returns the page the item opens.
    pub fn page(self) -> Page {
        match self {
            NavItem::Projects => Page::Projects,
            NavItem::Databases => Page::Databases,
            NavItem::Services => Page::Services,
            NavItem::Components => Page::Components,
            NavItem::TerminalPath => Page::TerminalPath,
            NavItem::Settings => Page::Settings,
        }
    }
}

impl Page {
    /// Returns the sidebar item that is highlighted on this page.
    pub fn nav_item(&self) -> NavItem {
        match self {
            Page::Projects | Page::Project(_, _) => NavItem::Projects,
            Page::Databases => NavItem::Databases,
            Page::Services => NavItem::Services,
            Page::Components => NavItem::Components,
            Page::TerminalPath => NavItem::TerminalPath,
            Page::Settings => NavItem::Settings,
        }
    }
}

/// The dialog shown above the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    NewProject,
    OnStart(ProjectId),
    DeleteProject(ProjectId),
    /// Duplicate with another version.
    DuplicateProject(ProjectId),
    StopExternal(ProjectId),
    /// Share a project on the internet.
    ShareProject(ProjectId),
    /// What the project check found in a project (1.3p, 1.3pb).
    ProjectProblems(ProjectId),
    AddInstance,
    /// Create database on an instance.
    CreateDatabase(String),
    /// Drop a database: instance and database.
    DropDatabase(String, String),
    /// Import into a database: the instance, and the database when one was picked.
    ImportDatabase(String, Option<String>),
    /// Create user on an instance.
    CreateUser(String),
    /// Edit access: instance and user.
    EditAccess(String, String),
    /// Reset password: instance and user.
    ResetPassword(String, String),
    /// Delete user: instance and user.
    DeleteUser(String, String),
    /// Set root's password on an instance.
    RootPassword(String),
    /// The config of an instance (2.8).
    InstanceConfig(String),
    /// Remove an instance (2.9), opened over its config.
    RemoveInstance(String),
    /// The log of a shared service or a database instance.
    ServiceLog(ServiceLog),
    /// Install component, on a component's tab when one is given.
    InstallComponent(Option<ComponentKind>),
    /// Re-attach or Stop the services left running by the last session.
    Leftovers,
    /// Settings → Clean up orphans.
    Orphans,
    /// Settings → Save with a new domain suffix: the settings to save after the confirmation.
    ChangeSuffix(Box<pendevo_core::settings::Settings>),
    /// The window was closed while projects or services still run.
    ConfirmQuit,
    /// Update PenDevo to a version: the confirmation, the progress or the failure (4.2 to
    /// 4.2d).
    Update(String),
    /// The last update did not start and PenDevo went back (4.2e).
    UpdateRolledBack,
    /// Settings › Local HTTPS › Renew: the confirmation (4.3).
    RenewHttps,
    /// Settings › Web and domains › Sharing › Disconnect: the confirmation (roadmap 42.6).
    DisconnectCloudflare,
}

/// What the user is looking at, kept for the session.
#[derive(Debug, Clone)]
pub struct UiState {
    pub page: Page,
    pub dialog: Option<Dialog>,
    /// The dialog that Quit PenDevo? or a toast's View log was opened over: it and its form
    /// come back when that dialog closes, so a New project or an Import that still runs
    /// stays in view with its Cancel.
    pub dialog_below: Option<Dialog>,
    pub projects: ProjectsState,
    /// The project page: the draft of unsaved settings and the Logs tab.
    pub project: ProjectPageState,
    /// The forms of the dialogs.
    pub dialogs: DialogForms,
    /// The Databases page: the selected instance.
    pub databases: DatabasesState,
    /// The Components page: the selected tab and the search.
    pub components: crate::ui::pages::components::ComponentsState,
    /// The Settings page: the unsaved draft.
    pub settings: SettingsState,
    /// The toasts on screen.
    pub toasts: ToastState,
    /// The window is closing: the "Stopping services" view replaces every page.
    pub closing: bool,
    /// When the closing began; after `closing::LIMIT` the view offers Close anyway.
    pub closing_started: Option<Instant>,
    /// Close anyway was clicked: the window closes without waiting for the rest.
    pub close_anyway: bool,
    /// The user answered Stop all and quit; the next frame starts closing.
    pub quit_confirmed: bool,
    /// Ctrl+S was pressed this frame: the open settings tab saves, if it can.
    pub save_shortcut: bool,
    /// Re-attach or Stop was chosen; the dialog does not open again for this session.
    pub leftovers_answered: bool,
    /// The tray icon is there, so the window can close to the tray.
    pub tray_available: bool,
    /// The user answered Keep running in tray; the next frame hides the window.
    pub hide_requested: bool,
    /// "Don't ask again" in Quit PenDevo?.
    pub quit_dont_ask: bool,
    /// Install the Web proxy shows its warning after Quit PenDevo (0.1c).
    pub proxy_quit_warning: bool,
    /// While the engine loads, the status line and its bar wait until this time, so a fast
    /// start stays quiet (design updates W). `None` shows them at once.
    pub loading_quiet_until: Option<Instant>,
    /// The running installs whose Cancel was clicked: their Cancel reads "Cancelling…".
    pub cancelling: crate::ui::widgets::cancel::Cancelling,
    /// Mailpit's Build list on the Services page is open (design updates AP.5).
    pub mailpit_build_open: bool,
    /// The notice after a rolled back update was answered; it does not open again this
    /// session.
    pub rollback_answered: bool,
    /// The close button of the old build notice (1.1q) was clicked; it stays away until
    /// PenDevo starts again.
    pub old_notice_hidden: bool,
    /// A project page has just opened: it asks the core to check the project once (roadmap
    /// 37.2).
    pub check_opened_project: bool,
    /// The tray menu is drawn over the window (design preview only, the "tray" variant).
    #[cfg(any(test, feature = "design-preview"))]
    pub preview_tray_menu: bool,
}

impl Default for UiState {
    fn default() -> UiState {
        UiState {
            page: Page::Projects,
            dialog: None,
            dialog_below: None,
            projects: ProjectsState::default(),
            project: ProjectPageState::default(),
            dialogs: DialogForms::default(),
            databases: DatabasesState::default(),
            components: Default::default(),
            settings: SettingsState::default(),
            toasts: ToastState::default(),
            closing: false,
            closing_started: None,
            close_anyway: false,
            quit_confirmed: false,
            save_shortcut: false,
            leftovers_answered: false,
            tray_available: false,
            hide_requested: false,
            quit_dont_ask: false,
            proxy_quit_warning: false,
            loading_quiet_until: None,
            cancelling: Default::default(),
            mailpit_build_open: false,
            rollback_answered: false,
            old_notice_hidden: false,
            check_opened_project: false,
            #[cfg(any(test, feature = "design-preview"))]
            preview_tray_menu: false,
        }
    }
}

impl UiState {
    /// Opens a page.
    ///
    /// * `page` - the page.
    pub fn navigate(&mut self, page: Page) {
        if let Page::Project(id, _) = &page {
            self.project.open(id, None);
            let same_project = matches!(&self.page, Page::Project(open, _) if open == id);
            if !same_project {
                self.check_opened_project = true;
            }
        }
        self.page = page;
    }

    /// Opens the Logs tab of a project with one process selected (View log).
    ///
    /// * `id` - the project.
    /// * `process` - the process key.
    pub fn view_log(&mut self, id: &ProjectId, process: &str) {
        self.navigate(Page::Project(id.clone(), ProjectTab::Logs));
        self.project.open(id, Some(process.to_owned()));
    }
}

/// Installs the fonts and applies the theme. Called once, before the first frame.
///
/// * `context` - the egui context.
pub fn set_up_context(context: &egui::Context) {
    ui::fonts::install(context);
    theme().apply(context);
}

/// Reads the keyboard shortcuts once per frame (spec: UI rules 19). Ctrl+N, Ctrl+F and
/// Ctrl+L are ignored while a text field has focus; Esc and Ctrl+S always work. Esc closes
/// the open popup, leaves an open dialog to close itself, or goes back from a project page.
///
/// * `context` - the egui context.
/// * `state` - the UI state to change.
/// * `snapshot` - the core's latest snapshot.
fn read_shortcuts(context: &egui::Context, state: &mut UiState, snapshot: &Snapshot) {
    let typing = context.egui_wants_keyboard_input();
    let save = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
    state.save_shortcut = context.input_mut(|input| input.consume_shortcut(&save));
    if !typing && state.dialog.is_none() {
        let new_project = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
        let search = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
        let logs = KeyboardShortcut::new(Modifiers::COMMAND, Key::L);
        if context.input_mut(|input| input.consume_shortcut(&new_project))
            && snapshot.proxy.version.is_some()
        {
            close_popups(state);
            state.dialog = Some(Dialog::NewProject);
        }
        if context.input_mut(|input| input.consume_shortcut(&search)) {
            close_popups(state);
            state.navigate(Page::Projects);
            context.memory_mut(|memory| memory.request_focus(search_id()));
        }
        if context.input_mut(|input| input.consume_shortcut(&logs))
            && let Page::Project(id, _) = &state.page
        {
            state.page = Page::Project(id.clone(), ProjectTab::Logs);
        }
    }
    if state.dialog.is_some() || egui::Popup::is_any_open(context) {
        return;
    }
    if !context.input(|input| input.key_pressed(Key::Escape)) {
        return;
    }
    if state.projects.filter_open
        || state.projects.menu.is_some()
        || state.projects.share_qr.is_some()
    {
        close_popups(state);
    } else if matches!(state.page, Page::Project(_, _)) {
        state.navigate(Page::Projects);
    }
}

/// Closes the popups the Projects page keeps open in its state.
///
/// * `state` - the UI state.
fn close_popups(state: &mut UiState) {
    state.projects.filter_open = false;
    state.projects.menu = None;
    state.projects.share_qr = None;
}

/// The eframe app.
pub struct PenDevoApp {
    core: CoreHandle,
    pub state: UiState,
    /// The id of the last clipboard text copied from the snapshot.
    copied_clipboard: u64,
    /// Whether closing the window stops services first. Off in the design preview, which
    /// closes itself after its screenshot.
    pub stops_services_on_close: bool,
    /// The tray icon, when Windows accepted it.
    #[cfg(windows)]
    tray: Option<Arc<pendevo_core::tray::TrayService>>,
    /// Set by the tray's Quit PenDevo; the next frame starts closing.
    tray_quit: Arc<AtomicBool>,
    /// The start's times until the first frame is drawn, then written to the log.
    start_log: Option<crate::start_log::StartLog>,
    /// Set when the window closes through Close anyway: `main` then exits without waiting
    /// for the services.
    closed_anyway: Arc<AtomicBool>,
    /// PenDevo was opened in the tray (`--tray`): the first frame hides the window, which
    /// eframe always shows once it has drawn it.
    hide_at_start: bool,
    /// Whether the window had focus at the last frame; getting it back re-checks the
    /// project folders and terminal processes (Command::WindowFocused).
    had_focus: bool,
}

impl PenDevoApp {
    /// Creates the app. Fonts and the theme are installed here, before the first frame.
    ///
    /// * `context` - the egui context.
    /// * `core` - the handle to the core.
    pub fn new(context: &egui::Context, core: CoreHandle) -> PenDevoApp {
        set_up_context(context);
        PenDevoApp::from_core(core)
    }

    /// Creates the app without touching a context (the snapshot tests set it up themselves).
    ///
    /// * `core` - the handle to the core.
    pub fn from_core(core: CoreHandle) -> PenDevoApp {
        PenDevoApp {
            core,
            state: UiState::default(),
            copied_clipboard: 0,
            stops_services_on_close: true,
            #[cfg(windows)]
            tray: None,
            tray_quit: Arc::new(AtomicBool::new(false)),
            start_log: None,
            closed_anyway: Arc::new(AtomicBool::new(false)),
            hide_at_start: false,
            had_focus: true,
        }
    }

    /// Opens the app hidden in the tray (`pendevo.exe --tray`, roadmap 22.1): the window is
    /// hidden after its first frame, and the tray icon shows it again.
    ///
    /// Returns the app.
    pub fn with_hidden_start(mut self) -> PenDevoApp {
        self.hide_at_start = true;
        self
    }

    /// Hands the app the start's times; the first frame adds its own and writes the line.
    ///
    /// * `start_log` - the times from `main`.
    ///
    /// Returns the app.
    pub fn with_start_log(mut self, start_log: crate::start_log::StartLog) -> PenDevoApp {
        self.start_log = Some(start_log);
        self
    }

    /// Hands the app the flag it sets when the window closes through Close anyway.
    ///
    /// * `flag` - read by `main` once the window has closed.
    ///
    /// Returns the app.
    pub fn with_closed_anyway(mut self, flag: Arc<AtomicBool>) -> PenDevoApp {
        self.closed_anyway = flag;
        self
    }

    /// Keeps the Loading state's status line and bar hidden for the first 0.3 s, so a fast
    /// start stays quiet (design updates W).
    ///
    /// Returns the app.
    pub fn with_quiet_loading(mut self) -> PenDevoApp {
        self.state.loading_quiet_until = Some(Instant::now() + LOADING_QUIET);
        self
    }

    /// Marks this app as PenDevo opening: the first snapshot its window reads decides which
    /// rows stay closed (design updates AC), even when the engine was faster than the first
    /// frame and no loading snapshot is ever seen. The design previews leave it out.
    ///
    /// Returns the app.
    pub fn with_rows_closed_at_open(mut self) -> PenDevoApp {
        self.state.projects.note_opening();
        self
    }

    /// Returns whether the Loading state shows its status line and bar now. While they still
    /// wait, a repaint is asked for the moment they are due.
    ///
    /// * `context` - the egui context.
    fn loading_status_shown(&self, context: &egui::Context) -> bool {
        let Some(until) = self.state.loading_quiet_until else {
            return true;
        };
        let now = Instant::now();
        if now >= until {
            return true;
        }
        context.request_repaint_after(until - now);
        false
    }

    /// Hands the app the tray icon, so the window can close to the tray.
    ///
    /// * `tray` - the tray icon.
    /// * `quit` - set by the tray's Quit PenDevo.
    ///
    /// Returns the app.
    #[cfg(windows)]
    pub fn with_tray(
        mut self,
        tray: Arc<pendevo_core::tray::TrayService>,
        quit: Arc<AtomicBool>,
    ) -> PenDevoApp {
        self.tray = Some(tray);
        self.tray_quit = quit;
        self
    }

    /// Returns whether the tray icon is there.
    fn has_tray(&self) -> bool {
        #[cfg(windows)]
        {
            self.tray.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Hides the window; PenDevo keeps running in the tray.
    fn hide_to_tray(&self) {
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            tray.hide_window();
        }
    }

    /// Draws one frame from a snapshot. Split from [`eframe::App::ui`] so the preview and
    /// the snapshot tests draw exactly what the app draws.
    ///
    /// * `ui` - the root ui.
    /// * `snapshot` - the core's latest snapshot.
    pub fn draw(&mut self, ui: &mut egui::Ui, snapshot: &Arc<Snapshot>) {
        self.state.cancelling.forget_ended(snapshot);
        self.state.projects.note_snapshot(snapshot);
        crate::ui::widgets::share_qr::forget_ended(&mut self.state, snapshot);
        if self.state.closing {
            let limit_reached = self
                .state
                .closing_started
                .is_some_and(|started| started.elapsed() >= ui::closing::LIMIT);
            if ui::closing::show(ui, snapshot, limit_reached) {
                self.state.close_anyway = true;
            }
            return;
        }
        // Before the first full snapshot: the Loading state, a locked sidebar, and no shortcuts,
        // dialogs or toasts (design updates W).
        let loading = snapshot.loading.as_ref();
        if loading.is_none() {
            read_shortcuts(ui.ctx(), &mut self.state, snapshot);
        }
        let theme = theme();
        let sidebar = Panel::left("nav")
            .exact_size(theme.sidebar_width)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme.sidebar)
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                let update = snapshot.update.available.as_ref();
                ui::sidebar::show(ui, &mut self.state, loading.is_some(), update);
            });
        // The sidebar's 1 pt border on the right.
        let rect = sidebar.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(rect.right() - 0.5, rect.top()),
                egui::pos2(rect.right() - 0.5, rect.bottom()),
            ],
            theme.line_stroke(),
        );
        let status_shown = loading.is_some() && self.loading_status_shown(ui.ctx());
        let page = CentralPanel::default()
            .frame(Frame::new().fill(theme.paper))
            .show(ui, |ui| match loading {
                Some(progress) => ui::pages::projects::loading::show(ui, progress, status_shown),
                None => ui::pages::show(ui, &mut self.state, snapshot, &self.core),
            })
            .response
            .rect
            // A page wider than the window (a wide table) must not move dialogs and toasts
            // off centre: they are placed on the visible part only.
            .intersect(ui.ctx().content_rect());
        if loading.is_some() {
            return;
        }
        if ui::dialogs::install_proxy::is_needed(snapshot) {
            // Nothing else can be used before the Web proxy is installed (design updates U).
            ui::dialogs::install_proxy::show(ui.ctx(), page, &mut self.state, snapshot, &self.core);
            // Closing the window during the download asks Quit PenDevo? over it.
            if self.state.dialog == Some(Dialog::ConfirmQuit) {
                ui::dialogs::show(ui.ctx(), page, &mut self.state, snapshot, &self.core);
            }
        } else {
            if !snapshot.leftovers.is_empty()
                && !self.state.leftovers_answered
                && self.state.dialog.is_none()
            {
                self.state.dialog = Some(Dialog::Leftovers);
            }
            if snapshot.update.rolled_back.is_some()
                && !self.state.rollback_answered
                && self.state.dialog.is_none()
            {
                self.state.dialog = Some(Dialog::UpdateRolledBack);
            }
            ui::dialogs::show(ui.ctx(), page, &mut self.state, snapshot, &self.core);
        }
        let clicked = ui::notifications::show(ui.ctx(), &mut self.state.toasts, snapshot, page);
        if let Some(clicked) = clicked {
            ui::notifications::act(clicked, &mut self.state, &self.core);
        }
        #[cfg(any(test, feature = "design-preview"))]
        if self.state.preview_tray_menu {
            crate::dev::tray_menu::show(ui.ctx(), snapshot);
        }
    }

    /// Handles closing the window (spec: UI rules 9, design updates R). Settings › General ›
    /// When the window is closed decides: Keep running in the tray hides the window; Stop
    /// everything and quit stops at once; Ask shows Quit PenDevo? while projects, services or
    /// tasks run. With nothing running but the Web proxy, Ask and Quit close the window at once
    /// and the proxy stops after it. Once the snapshot says every task has ended and everything
    /// has stopped, the window closes; Close anyway, offered after `closing::LIMIT`, closes it
    /// at once. The tray's Quit PenDevo starts the stop without asking.
    ///
    /// * `context` - the egui context.
    /// * `snapshot` - the core's latest snapshot.
    fn handle_close(&mut self, context: &egui::Context, snapshot: &Snapshot) {
        let done = snapshot
            .closing
            .as_ref()
            .is_some_and(|closing| closing.done);
        // Update and restart: everything has stopped and the new files are in place; the
        // window closes and PenDevo starts the new version as it ends (roadmap 27.3).
        if snapshot.update.restart {
            context.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let requested = context.input(|input| input.viewport().close_requested());
        let nothing_runs = ui::dialogs::confirm_quit::running_items(snapshot).is_empty();
        self.state.tray_available = self.has_tray();
        if snapshot.loading.is_some() {
            // Closing while PenDevo loads closes it at once, whatever the settings say; the
            // engine then starts nothing (design updates W). A close request is let through.
            if self.tray_quit.swap(false, Ordering::SeqCst) {
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if self.tray_quit.swap(false, Ordering::SeqCst) && !self.state.closing {
            self.state.dialog = None;
            self.state.dialog_below = None;
            self.state.quit_confirmed = true;
        }
        if self.state.hide_requested {
            self.state.hide_requested = false;
            self.hide_to_tray();
        }
        if requested && !done {
            if self.state.closing {
                if !self.state.close_anyway {
                    context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            } else {
                match snapshot.settings.close_action {
                    CloseAction::KeepInTray if self.has_tray() => {
                        context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        self.hide_to_tray();
                    }
                    CloseAction::Quit => {
                        if !nothing_runs {
                            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                            self.state.quit_confirmed = true;
                        }
                    }
                    CloseAction::Ask | CloseAction::KeepInTray => {
                        if !nothing_runs {
                            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                            ui::dialogs::open_over(&mut self.state, Dialog::ConfirmQuit);
                        }
                    }
                }
            }
        }
        if self.state.quit_confirmed {
            self.state.quit_confirmed = false;
            self.state.closing = true;
            self.state.closing_started = Some(Instant::now());
            self.core.send(Command::StopAllForExit);
        }
        if self.state.closing {
            if self.state.close_anyway && !done {
                // What still stops or cancels is ended with PenDevo (its Job Object).
                self.closed_anyway.store(true, Ordering::SeqCst);
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if done {
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                context.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }
}

impl eframe::App for PenDevoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // eframe shows the window after drawing this frame; this command is carried out right
        // after that, before Windows draws the window on screen.
        if std::mem::take(&mut self.hide_at_start) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        let focused = ui
            .ctx()
            .input(|input| input.viewport().focused.unwrap_or(true));
        if focused && !self.had_focus {
            self.core.send(Command::WindowFocused);
        }
        self.had_focus = focused;
        let snapshot = self.core.snapshot();
        if let Some(clipboard) = &snapshot.clipboard
            && clipboard.id != self.copied_clipboard
        {
            ui.ctx().copy_text(clipboard.text.clone());
            self.copied_clipboard = clipboard.id;
        }
        if self.stops_services_on_close {
            self.handle_close(&ui.ctx().clone(), &snapshot);
        }
        self.draw(ui, &snapshot);
        if let Some(start_log) = self.start_log.take() {
            pendevo_core::applog::info(&start_log.first_frame_line());
            // Roadmap 42.6b: after the first frame, read the exe into the file cache so a
            // page's first visit after a cold start from an HDD does not freeze.
            pendevo_core::exe_warmup::start();
        }
    }

    /// Keeps only the window's size and position between starts, not egui's widget memory
    /// (scroll offsets, open popups), so PenDevo always opens on a clean page.
    ///
    /// Returns `false`.
    fn persist_egui_memory(&self) -> bool {
        false
    }
}
