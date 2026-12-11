//! The tray icon (roadmap milestone 16): what its right-click menu lists, what each choice
//! does, its tooltip, and the Windows notifications shown while PenDevo's window is hidden.
//!
//! The menu and the texts are built here from the snapshot, so they can be tested without
//! Windows; [`TrayService`] runs them on the tray icon from `platform::windows`.

use crate::api::{Command, NoticeLevel, OpenTarget, ProjectStatus, Snapshot};
use crate::project::ProjectId;

/// One line of the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    /// A choice. `id` is what the menu reports back; it indexes the actions of [`Menu`].
    Action {
        id: u32,
        text: String,
        checked: bool,
        enabled: bool,
        /// Drawn in bold: what a left click on the icon does.
        default: bool,
    },
    Separator,
    /// A line that opens more choices.
    Submenu {
        text: String,
        checked: bool,
        items: Vec<MenuItem>,
    },
}

/// What a menu choice does.
#[derive(Debug, Clone)]
pub enum TrayAction {
    /// Show PenDevo's window.
    OpenWindow,
    /// Send a command to the core.
    Command(Box<Command>),
    /// Stop these projects (Stop all projects).
    StopProjects(Vec<ProjectId>),
    /// Show the window and quit: stop everything, then exit.
    Quit,
}

/// Returns the action that sends a command to the core.
///
/// * `command` - the command.
fn command(command: Command) -> TrayAction {
    TrayAction::Command(Box::new(command))
}

/// The tray menu: its lines, and the action of each choice by id.
#[derive(Debug, Clone, Default)]
pub struct Menu {
    pub items: Vec<MenuItem>,
    /// The action of choice `id` is `actions[id - 1]`.
    pub actions: Vec<TrayAction>,
}

impl Menu {
    /// Adds a choice and returns its line.
    ///
    /// * `text` - the text shown.
    /// * `action` - what choosing it does.
    /// * `enabled` - false greys it out.
    ///
    /// Returns the menu line, to put in a list.
    fn action(&mut self, text: &str, action: TrayAction, enabled: bool) -> MenuItem {
        self.actions.push(action);
        MenuItem::Action {
            id: u32::try_from(self.actions.len()).unwrap_or(u32::MAX),
            text: text.to_owned(),
            checked: false,
            enabled,
            default: false,
        }
    }

    /// Returns the action of a choice the menu reported.
    ///
    /// * `id` - the id of the chosen line.
    ///
    /// Returns the action, or `None` for an id this menu does not have.
    pub fn chosen(&self, id: u32) -> Option<&TrayAction> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        self.actions.get(index)
    }
}

/// Builds the tray menu from the latest snapshot.
///
/// * `snapshot` - what runs now.
///
/// Returns the menu with the action of each choice.
pub fn menu(snapshot: &Snapshot) -> Menu {
    let mut menu = Menu::default();
    let mut items = Vec::new();
    let mut open = menu.action("Open PenDevo", TrayAction::OpenWindow, true);
    if let MenuItem::Action { default, .. } = &mut open {
        *default = true;
    }
    items.push(open);
    items.push(MenuItem::Separator);
    // Before the first full snapshot there is nothing to start or stop (design updates W).
    if snapshot.loading.is_some() {
        items.push(menu.action("Loading…", TrayAction::OpenWindow, false));
        items.push(MenuItem::Separator);
        items.push(menu.action("Quit PenDevo", TrayAction::Quit, true));
        menu.items = items;
        return menu;
    }

    let mut projects: Vec<&crate::api::ProjectView> = snapshot.projects.iter().collect();
    projects.sort_by_key(|view| view.project.name.to_string().to_lowercase());
    let mut project_lines = Vec::new();
    let mut running = Vec::new();
    for view in projects {
        let id = view.project.name.clone();
        let name = view.project.name.to_string();
        let url = snapshot
            .https
            .url(&view.project.domain, snapshot.settings.proxy.port);
        let open_url = command(Command::Open(OpenTarget::Url(url)));
        let enabled = !view.busy;
        let (suffix, checked, choices) = match view.status {
            ProjectStatus::Running => {
                running.push(id.clone());
                let choices = vec![
                    menu.action("Open in browser", open_url, true),
                    menu.action(
                        "Restart",
                        command(Command::RestartProject(id.clone())),
                        enabled,
                    ),
                    menu.action("Stop", command(Command::StopProject(id)), enabled),
                ];
                ("", true, choices)
            }
            ProjectStatus::Starting => {
                running.push(id.clone());
                let choices = vec![menu.action("Stop", command(Command::StopProject(id)), enabled)];
                (" · starting", true, choices)
            }
            ProjectStatus::Stopping => {
                let choices = vec![menu.action("Open PenDevo", TrayAction::OpenWindow, true)];
                (" · stopping", true, choices)
            }
            ProjectStatus::InTerminal => {
                let choices = vec![
                    menu.action("Open in browser", open_url, true),
                    menu.action("Open PenDevo", TrayAction::OpenWindow, true),
                ];
                (" · in a terminal", true, choices)
            }
            ProjectStatus::Crashed => {
                let choices = vec![
                    menu.action("Start", command(Command::StartProject(id)), enabled),
                    menu.action("Open PenDevo", TrayAction::OpenWindow, true),
                ];
                (" · crashed", false, choices)
            }
            ProjectStatus::NotSetUp => {
                let choices = vec![menu.action("Set up in PenDevo", TrayAction::OpenWindow, true)];
                (" · not set up", false, choices)
            }
            ProjectStatus::Stopped => {
                let choices =
                    vec![menu.action("Start", command(Command::StartProject(id)), enabled)];
                ("", false, choices)
            }
        };
        project_lines.push(MenuItem::Submenu {
            text: format!("{name}{suffix}"),
            checked,
            items: choices,
        });
    }
    if project_lines.is_empty() {
        project_lines.push(menu.action("No projects yet", TrayAction::OpenWindow, false));
    }
    items.push(MenuItem::Submenu {
        text: "Projects".to_owned(),
        checked: false,
        items: project_lines,
    });

    let mut service_lines = Vec::new();
    for view in &snapshot.instances {
        let name = view.instance.name.clone();
        let label = format!(
            "{} · :{}",
            snapshot.instance_label(&name),
            view.instance.port.0
        );
        let enabled = view.busy.is_none();
        let up = view.state.is_up();
        let choices = if up {
            vec![
                menu.action(
                    "Restart",
                    command(Command::RestartInstance(name.clone())),
                    enabled,
                ),
                menu.action("Stop", command(Command::StopInstance(name)), enabled),
            ]
        } else {
            vec![menu.action("Start", command(Command::StartInstance(name)), enabled)]
        };
        // A crashed or busy instance names its status, with the words the pages use.
        let shows_status =
            view.status == crate::api::InstanceStatus::Crashed || view.status.is_busy();
        service_lines.push(MenuItem::Submenu {
            text: if shows_status {
                format!("{label} · {}", view.status.word().to_lowercase())
            } else {
                label
            },
            checked: up,
            items: choices,
        });
    }
    if snapshot.mailpit.version.is_some() {
        let up = snapshot.mailpit.state.is_up();
        let enabled = !snapshot.mailpit.busy;
        let choices = if up {
            vec![
                menu.action("Restart", command(Command::RestartMailpit), enabled),
                menu.action("Stop", command(Command::StopMailpit), enabled),
            ]
        } else {
            vec![menu.action("Start", command(Command::StartMailpit), enabled)]
        };
        service_lines.push(MenuItem::Submenu {
            text: "Mailpit".to_owned(),
            checked: up,
            items: choices,
        });
    }
    if service_lines.is_empty() {
        service_lines.push(menu.action("No services yet", TrayAction::OpenWindow, false));
    }
    items.push(MenuItem::Submenu {
        text: "Services".to_owned(),
        checked: false,
        items: service_lines,
    });

    let any_running = !running.is_empty();
    items.push(menu.action(
        "Stop all projects",
        TrayAction::StopProjects(running),
        any_running,
    ));
    items.push(MenuItem::Separator);
    items.push(menu.action("Quit PenDevo", TrayAction::Quit, true));
    menu.items = items;
    menu
}

/// Returns the tray icon's tooltip, such as "PenDevo · 3 projects running · 1 crashed".
///
/// * `snapshot` - what runs now.
///
/// Returns the text, at most 127 characters as Windows allows.
pub fn tooltip(snapshot: &Snapshot) -> String {
    if snapshot.loading.is_some() {
        return "PenDevo · loading…".to_owned();
    }
    let mut running = 0;
    let mut crashed = 0;
    for view in &snapshot.projects {
        match view.status {
            ProjectStatus::Starting | ProjectStatus::Running | ProjectStatus::InTerminal => {
                running += 1;
            }
            ProjectStatus::Crashed => crashed += 1,
            ProjectStatus::Stopped | ProjectStatus::Stopping | ProjectStatus::NotSetUp => {}
        }
    }
    let mut text = if running == 0 {
        "PenDevo · no projects running".to_owned()
    } else if running == 1 {
        "PenDevo · 1 project running".to_owned()
    } else {
        format!("PenDevo · {running} projects running")
    };
    if crashed > 0 {
        text.push_str(&format!(" · {crashed} crashed"));
    }
    text.chars().take(127).collect()
}

/// Returns the error notices that came after the last one seen, as notification texts.
///
/// * `snapshot` - the latest snapshot.
/// * `seen` - the id of the last notice already looked at; moved past the new ones.
///
/// Returns one text per new error, oldest first.
pub fn new_errors(snapshot: &Snapshot, seen: &mut u64) -> Vec<String> {
    let mut texts = Vec::new();
    for notice in &snapshot.notices {
        if notice.id <= *seen {
            continue;
        }
        *seen = notice.id;
        if notice.level == NoticeLevel::Error {
            texts.push(notice.text.replace("{ago}", "just now"));
        }
    }
    texts
}

#[cfg(windows)]
pub use service::TrayService;

#[cfg(windows)]
mod service {
    use std::sync::{Arc, Mutex, OnceLock};

    use super::{Menu, TrayAction, menu, new_errors, tooltip};
    use crate::api::{Command, CoreHandle};
    use crate::platform::windows::{AppWindow, NotificationKind, Tray, TrayEvent, find_app_window};
    use crate::sync::lock;

    /// The title of PenDevo's window, which is how its window is found.
    const WINDOW_TITLE: &str = "PenDevo";

    /// What the tray icon needs from the app.
    pub type QuitCallback = Box<dyn Fn() + Send + Sync>;

    /// The tray icon while PenDevo runs; dropping it removes the icon.
    pub struct TrayService {
        tray: Tray,
        shared: Arc<Shared>,
        /// The first hide of the session shows a notification that PenDevo still runs.
        told_about_tray: Mutex<bool>,
    }

    /// What the tray's own thread and the app both use.
    struct Shared {
        core: CoreHandle,
        on_quit: QuitCallback,
        /// The menu that is open, or was opened last, to look up the choice.
        menu: Mutex<Menu>,
        /// The last notice id looked at for crash notifications.
        seen_notice: Mutex<u64>,
        /// The last tooltip set, so it is only sent to Windows when it changes.
        tooltip: Mutex<String>,
        /// PenDevo's window, found on first use.
        window: OnceLock<AppWindow>,
    }

    impl std::fmt::Debug for TrayService {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("TrayService")
        }
    }

    impl Shared {
        /// Returns PenDevo's window, looking for it the first time.
        fn window(&self) -> Option<AppWindow> {
            if let Some(window) = self.window.get() {
                return Some(*window);
            }
            let window = find_app_window(std::process::id(), WINDOW_TITLE)?;
            Some(*self.window.get_or_init(|| window))
        }

        /// Shows PenDevo's window, restored and in front.
        fn show_window(&self) {
            if let Some(window) = self.window() {
                window.show();
            }
        }

        /// Carries out a menu choice.
        ///
        /// * `action` - the chosen action.
        fn act(&self, action: TrayAction) {
            match action {
                TrayAction::OpenWindow => self.show_window(),
                TrayAction::Command(command) => self.core.send(*command),
                TrayAction::StopProjects(projects) => {
                    for project in projects {
                        self.core.send(Command::StopProject(project));
                    }
                }
                TrayAction::Quit => {
                    self.show_window();
                    (self.on_quit)();
                }
            }
        }
    }

    impl TrayService {
        /// Puts PenDevo's icon in the tray.
        ///
        /// * `core` - the handle to the engine, for the menu's commands and texts.
        /// * `on_quit` - called when Quit PenDevo is chosen, after the window is shown.
        ///
        /// Returns the service, or the error when Windows refused the icon.
        pub fn start(core: CoreHandle, on_quit: QuitCallback) -> std::io::Result<TrayService> {
            let snapshot = core.snapshot();
            let first_tooltip = tooltip(&snapshot);
            let seen = snapshot
                .notices
                .iter()
                .map(|notice| notice.id)
                .max()
                .unwrap_or(0);
            let shared = Arc::new(Shared {
                core,
                on_quit,
                menu: Mutex::new(Menu::default()),
                seen_notice: Mutex::new(seen),
                tooltip: Mutex::new(first_tooltip.clone()),
                window: OnceLock::new(),
            });
            let for_menu = Arc::clone(&shared);
            let for_events = Arc::clone(&shared);
            let tray = Tray::start(
                &first_tooltip,
                Box::new(move || {
                    let built = menu(&for_menu.core.snapshot());
                    let items = built.items.clone();
                    *lock(&for_menu.menu) = built;
                    items
                }),
                Box::new(move |event| match event {
                    TrayEvent::Open => for_events.show_window(),
                    TrayEvent::Chosen(id) => {
                        let action = lock(&for_events.menu).chosen(id).cloned();
                        if let Some(action) = action {
                            for_events.act(action);
                        }
                    }
                }),
            )?;
            Ok(TrayService {
                tray,
                shared,
                told_about_tray: Mutex::new(false),
            })
        }

        /// Updates the tooltip and shows a notification for each new crash while the window
        /// is hidden. Call after every new snapshot.
        pub fn snapshot_changed(&self) {
            let snapshot = self.shared.core.snapshot();
            let text = tooltip(&snapshot);
            {
                let mut last = lock(&self.shared.tooltip);
                if *last != text {
                    self.tray.set_tooltip(&text);
                    *last = text;
                }
            }
            let errors = {
                let mut seen = lock(&self.shared.seen_notice);
                new_errors(&snapshot, &mut seen)
            };
            if errors.is_empty() {
                return;
            }
            let hidden = self
                .shared
                .window()
                .is_some_and(|window| !window.is_visible());
            if hidden {
                for text in errors {
                    self.tray.notify("PenDevo", &text, NotificationKind::Error);
                }
            }
        }

        /// Hides PenDevo's window: closing it with Keep running in the tray. The first time
        /// in a session a notification says where PenDevo went.
        ///
        /// Returns whether the window was found and hidden.
        pub fn hide_window(&self) -> bool {
            let Some(window) = self.shared.window() else {
                return false;
            };
            window.hide();
            let mut told = lock(&self.told_about_tray);
            if !*told {
                *told = true;
                self.tray.notify(
                    "PenDevo is still running",
                    "Your projects and services keep running. Click the PenDevo icon to open \
                     it again, or right-click it to quit.",
                    NotificationKind::Info,
                );
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::api::{Notice, ProjectView};
    use crate::project::tests::php_project;

    fn project(name: &str, status: ProjectStatus) -> ProjectView {
        ProjectView {
            waiting_for: None,
            failed_link: None,
            http: Default::default(),
            problems: Vec::new(),
            code_removal: None,
            live: None,
            project: php_project(name, 8080, 9100),
            status,
            processes: Vec::new(),
            error: None,
            progress: None,
            suggestion: None,
            terminal_process: None,
            warning: None,
            local_url: None,
            last_started_ms: None,
            busy: false,
            log_folder: PathBuf::new(),
            framework: None,
            folder_info: Default::default(),
            newer_installed: Vec::new(),
            has_htaccess: false,
            url_rewriting: None,
            share: None,
            missing_builds: Vec::new(),
            vite_hot: false,
        }
    }

    /// Returns an action as text, since commands cannot be compared directly.
    fn described(action: Option<&TrayAction>) -> String {
        format!("{action:?}")
    }

    fn labels(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                MenuItem::Action { text, .. } => text.clone(),
                MenuItem::Separator => "-".to_owned(),
                MenuItem::Submenu { text, .. } => format!("{text} >"),
            })
            .collect()
    }

    #[test]
    fn while_loading_the_menu_offers_no_project_or_service_actions() {
        let snapshot = Snapshot {
            loading: Some(crate::api::StartProgress::default()),
            ..Snapshot::default()
        };
        let built = menu(&snapshot);
        assert_eq!(
            labels(&built.items),
            ["Open PenDevo", "-", "Loading…", "-", "Quit PenDevo"]
        );
        let MenuItem::Action { enabled, .. } = &built.items[2] else {
            panic!("Loading… is a line");
        };
        assert!(!enabled);
        assert_eq!(built.actions.len(), 3);
        assert!(
            built.actions.iter().all(|action| !matches!(
                action,
                TrayAction::Command(_) | TrayAction::StopProjects(_)
            ))
        );
        assert_eq!(tooltip(&snapshot), "PenDevo · loading…");
    }

    #[test]
    fn the_menu_lists_projects_by_name_with_their_choices() {
        let snapshot = Snapshot {
            projects: vec![
                project("shop", ProjectStatus::Running),
                project("blog", ProjectStatus::Crashed),
                project("api", ProjectStatus::Stopped),
            ],
            ..Snapshot::default()
        };
        let built = menu(&snapshot);
        assert_eq!(
            labels(&built.items),
            [
                "Open PenDevo",
                "-",
                "Projects >",
                "Services >",
                "Stop all projects",
                "-",
                "Quit PenDevo"
            ]
        );
        let MenuItem::Submenu { items, .. } = &built.items[2] else {
            panic!("Projects is a submenu");
        };
        assert_eq!(labels(items), ["api >", "blog · crashed >", "shop >"]);
        let MenuItem::Submenu {
            items: shop,
            checked,
            ..
        } = &items[2]
        else {
            panic!("a project is a submenu");
        };
        assert!(checked, "a running project is ticked");
        assert_eq!(labels(shop), ["Open in browser", "Restart", "Stop"]);
        let MenuItem::Action { id, .. } = &shop[2] else {
            panic!("Stop is a choice");
        };
        assert_eq!(
            described(built.chosen(*id)),
            described(Some(&command(Command::StopProject(
                ProjectId::new("shop").unwrap()
            ))))
        );
    }

    #[test]
    fn stop_all_stops_only_running_projects_and_is_grey_without_any() {
        let mut snapshot = Snapshot {
            projects: vec![project("api", ProjectStatus::Stopped)],
            ..Snapshot::default()
        };
        let MenuItem::Action { enabled, .. } = &menu(&snapshot).items[4] else {
            panic!("Stop all projects is a choice");
        };
        assert!(!enabled, "nothing to stop");

        snapshot
            .projects
            .push(project("shop", ProjectStatus::Running));
        let built = menu(&snapshot);
        let MenuItem::Action { id, enabled, .. } = &built.items[4] else {
            panic!("Stop all projects is a choice");
        };
        assert!(enabled);
        assert_eq!(
            described(built.chosen(*id)),
            described(Some(&TrayAction::StopProjects(vec![
                ProjectId::new("shop").unwrap()
            ])))
        );
        assert!(built.chosen(0).is_none());
        assert!(built.chosen(999).is_none());
    }

    #[test]
    fn the_tooltip_counts_running_and_crashed_projects() {
        let mut snapshot = Snapshot::default();
        assert_eq!(tooltip(&snapshot), "PenDevo · no projects running");
        snapshot.projects = vec![
            project("a", ProjectStatus::Running),
            project("b", ProjectStatus::Running),
            project("c", ProjectStatus::Crashed),
        ];
        assert_eq!(
            tooltip(&snapshot),
            "PenDevo · 2 projects running · 1 crashed"
        );
    }

    #[test]
    fn only_new_errors_become_notifications() {
        let notice = |id: u64, level: NoticeLevel| Notice {
            id,
            level,
            text: format!("notice {id} {{ago}}"),
            at_ms: 0,
            action: None,
        };
        let snapshot = Snapshot {
            notices: vec![
                notice(1, NoticeLevel::Error),
                notice(2, NoticeLevel::Info),
                notice(3, NoticeLevel::Error),
            ],
            ..Snapshot::default()
        };
        let mut seen = 1;
        assert_eq!(new_errors(&snapshot, &mut seen), ["notice 3 just now"]);
        assert_eq!(seen, 3);
        assert!(new_errors(&snapshot, &mut seen).is_empty());
    }
}
