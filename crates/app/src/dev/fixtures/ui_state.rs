//! The UI state of each screen: the page, an open dialog and its unsaved edits.

use std::path::PathBuf;

use pendevo_core::builds::Arch;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::instance::Engine;
use pendevo_core::project::{ProjectId, RunIn, Runtime, Template, WebServer};
use pendevo_core::settings::{ProjectSort, RuntimeFilter, StatusTab, WebServerKind};

use super::builders::{build_id, id};
use super::snapshot;
use crate::app::{Dialog, Page, ProjectTab, UiState};
use crate::ui::dialogs::db_form::Ticks;
use crate::ui::dialogs::service_log::ServiceLog;
use crate::ui::dialogs::{
    add_instance, create_database, create_user, edit_access, import_database, install_component,
    instance_config, new_project, reset_password,
};
use crate::ui::pages::databases::BackupsCardState;
use crate::ui::pages::databases::search::RestoreAsk;
use crate::ui::pages::settings::{self, SettingsTab};

/// Puts the UI in the state a screen shows: the page, an open dialog or popup.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
pub fn set_up(screen: &str, state: &mut UiState) {
    if screen == "1.1" || screen == "1.1p" {
        // The design shows the row under the pointer; a preview has no pointer.
        state.projects.preview_hover = ProjectId::new("docs-vite").ok();
    }
    let view = &mut state.projects.view;
    match screen {
        "1.1c" => {
            view.status = StatusTab::Running;
            view.runtime = vec![RuntimeFilter::Php];
        }
        "1.1d" => {
            view.runtime = vec![RuntimeFilter::Php];
            state.projects.filter_open = true;
        }
        "1.1e" => {
            view.runtime = vec![
                RuntimeFilter::PhpVersion("8.4".to_owned()),
                RuntimeFilter::PhpVersion("8.3".to_owned()),
                RuntimeFilter::Bun,
            ];
            view.web_server = vec![WebServerKind::Nginx];
            view.template = vec![
                Template::Laravel,
                Template::WordPress,
                Template::Nuxt,
                Template::Existing,
                Template::Joomla,
                Template::Vite,
            ];
        }
        // Sorted by name, the starting row would be below the fold.
        "1.1b" | "1.1m" | "1.1o" => view.sort = ProjectSort::LastStarted,
        "closing"
        | "closing-long"
        | "closing-starting"
        | "closing-initializing"
        | "closing-tasks"
        | "closing-cloudflare" => {
            state.closing = true;
        }
        "closing-limit" => {
            // The closing began longer ago than the limit: Close anyway shows.
            state.closing = true;
            state.closing_started = std::time::Instant::now()
                .checked_sub(crate::ui::closing::LIMIT + std::time::Duration::from_secs(1));
        }
        "1.2" => state.projects.menu = Some(id("joomla-demo")),
        "1.2b" => {
            // The row nearest the bottom of the visible list (sorted by name).
            state.projects.menu = Some(id("shop-api"));
            state.projects.preview_hover = Some(id("shop-api"));
        }
        _ => {}
    }
    if screen != "1.1" {
        state.projects.view_loaded = true;
    }
    if screen.starts_with("1.3") {
        set_up_project_page(screen, state);
    }
    match screen {
        "1.4" => {
            let mut form = new_project::Form::new(Template::Joomla);
            form.name = "joomla-demo-2".to_owned();
            form.name_edited = true;
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.4c" | "1.4d" | "1.4ds" | "1.4e" => {
            let mut form = new_project::Form::new(Template::Joomla);
            form.name = "joomla-demo-2".to_owned();
            form.name_edited = true;
            if screen == "1.4d" {
                form.start_with = vec!["mysql-8.4".to_owned(), "redis-8.10".to_owned()];
                form.start_with_edited = true;
            }
            if screen == "1.4ds" {
                form.start_with = vec!["mysql-8.4".to_owned(), "meilisearch-1.59".to_owned()];
                form.start_with_edited = true;
            }
            form.start_with_open = screen != "1.4c";
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.4f" | "1.4g" => {
            let (template, name) = if screen == "1.4f" {
                (Template::Laravel, "crm-app")
            } else {
                (Template::Blank, "api-php")
            };
            let mut form = new_project::Form::new(template);
            form.name = name.to_owned();
            form.name_edited = true;
            form.php = build_id(&snapshot(screen), ComponentKind::Php, "8.4.15");
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.1n" => {
            // Running only, so shop-api's open row is above the fold.
            state.projects.preview_terminal_tip = Some(id("joomla-demo"));
            state.projects.view.status = StatusTab::Running;
        }
        "1.4b" => {
            let mut form = new_project::Form::new(Template::Blank);
            form.name = "landing".to_owned();
            form.name_edited = true;
            form.runtime = new_project::RuntimeKind::Node;
            state.dialog = Some(Dialog::NewProject);
            state.dialogs.new_project = Some(form);
        }
        "1.5" => state.dialog = Some(Dialog::OnStart(id("joomla-demo"))),
        _ if screen.starts_with("2.") => set_up_databases(screen, state),
        "3.1" => state.navigate(Page::Services),
        "3.1b" => {
            state.navigate(Page::Services);
            state.mailpit_build_open = true;
        }
        "3.2" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Php);
        }
        "3.2a" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Adminer);
        }
        "3.2g" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Git);
        }
        "3.2c" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Php);
        }
        "3.2d" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Mariadb);
        }
        "4.1" | "4.1f" | "4.1g" | "4.1h" | "4.1i" => state.navigate(Page::Settings),
        "4.2" | "4.2b" | "4.2c" | "4.2d" => {
            state.navigate(Page::Settings);
            state.dialog = Some(Dialog::Update("0.3.0".to_owned()));
        }
        "4.1b" => {
            // An unsaved edit on New projects: memory_limit 512M changed to 1G.
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::NewProjects;
            let snapshot = snapshot("4.1b");
            let mut form = settings::Form::from_settings(&snapshot.settings, &snapshot);
            form.memory_limit = "1G".to_owned();
            state.settings.form = Some(form);
        }
        "4.1e" => {
            // 4.1b's unsaved edit, and two settings changed outside the page meanwhile.
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::NewProjects;
            let snapshot = snapshot("4.1e");
            let mut opened = snapshot.settings.clone();
            opened.defaults.php = Some(build_id(&snapshot, ComponentKind::Php, "8.3.14"));
            opened.defaults.web_server = WebServerKind::Apache;
            let mut form = settings::Form::from_settings(&opened, &snapshot);
            form.memory_limit = "1G".to_owned();
            state.settings.form = Some(form);
            state.settings.baseline = Some(opened);
        }
        "4.1c" | "https" | "sharing" | "dns" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
        }
        "4.1d" => {
            // A field typed wrong on Web and domains while Ports and network is open.
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::PortsAndNetwork;
            let snapshot = snapshot("4.1d");
            let mut form = settings::Form::from_settings(&snapshot.settings, &snapshot);
            form.https_port = form.proxy_port.clone();
            state.settings.form = Some(form);
        }
        "5.1" | "5.1g" | "5.1h" | "5.1n" => state.navigate(Page::TerminalPath),
        "1.8" => state.dialog = Some(Dialog::ShareProject(id("shop-api"))),
        "1.8b" => state.dialog = Some(Dialog::ShareProject(id("blog-wp"))),
        "share-setup" => state.dialog = Some(Dialog::ShareProject(id("blog-wp"))),
        "1.1i" => {
            // Running only, so shop-api's open row is above the fold.
            state.projects.open_rows.insert(id("shop-api"), true);
            state.projects.view.status = StatusTab::Running;
        }
        "orphans" => {
            state.navigate(Page::Settings);
            state.dialog = Some(Dialog::Orphans);
        }
        "quit" | "quit-long" => {
            state.dialog = Some(Dialog::ConfirmQuit);
            state.tray_available = true;
        }
        "suffix" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
            let mut settings = snapshot("suffix").settings;
            settings.proxy.domain_suffix = "test".to_owned();
            state.dialog = Some(Dialog::ChangeSuffix(Box::new(settings)));
        }
        "0.1c" => state.proxy_quit_warning = true,
        // Not a design screen: 0.1b after Cancel was clicked (design updates U).
        "0.1b-cancelling" => state.cancelling.remember(3),
        "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Php);
            state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Php)));
            let mut form = install_component::Form::new(ComponentKind::Php);
            if screen == "3.3" {
                form.search = "8.5".to_owned();
            } else if screen.starts_with("3.3c") {
                form.search = "8.5".to_owned();
                form.picked = Some(("8.5.12".to_owned(), Arch::X64));
            } else {
                form.search = "5.6".to_owned();
                form.picked = Some(("5.6.40".to_owned(), Arch::X86));
            }
            state.dialogs.install_component = Some(form);
            if screen == "3.3c-cancelling" {
                // Not a design screen: 3.3c after Cancel was clicked (design updates U).
                state.cancelling.remember(8);
            }
        }
        "3.3d" => {
            state.navigate(Page::Components);
            state.components.tab = Some(ComponentKind::Node);
            state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Node)));
            state.dialogs.install_component =
                Some(install_component::Form::new(ComponentKind::Node));
        }
        "3.4" => {
            state.navigate(Page::Services);
            state.dialog = Some(Dialog::ServiceLog(ServiceLog::Proxy));
        }
        "1.6" => state.dialog = Some(Dialog::DeleteProject(id("joomla-demo"))),
        "1.7" => state.dialog = Some(Dialog::DuplicateProject(id("shop-api"))),
        _ => {}
    }
    if screen == "1.1o" {
        for name in ["shop-next", "landing-nuxt"] {
            state.projects.open_rows.insert(id(name), true);
        }
    }
    if screen == "1.1m" {
        for name in ["wp-test", "blog-wp"] {
            state.projects.open_rows.insert(id(name), true);
        }
    }
    if screen == "1.1f" {
        for name in ["joomla-demo", "shop-api"] {
            state.projects.open_rows.insert(id(name), true);
        }
    }
}

/// Opens the Databases page and the dialog of a 2.x screen, with the passwords of the
/// designs instead of random ones.
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
pub(super) fn set_up_databases(screen: &str, state: &mut UiState) {
    const PASSWORD: &str = "kq8-Vt2r-Xw9p-4mZ";
    let instance = "mysql-8.4";
    state.navigate(Page::Databases);
    state.databases.selected = Some(instance.to_owned());
    let dialog = match screen {
        "2.2" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                version: "8.0.46".to_owned(),
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.3" => {
            let mut form = create_database::Form::new(instance);
            form.name = "crm".to_owned();
            form.user = "crm".to_owned();
            form.password = PASSWORD.to_owned();
            state.dialogs.create_database = Some(form);
            Some(Dialog::CreateDatabase(instance.to_owned()))
        }
        "2.4" => {
            let mut form = create_user::Form::new(instance);
            form.name = "shop".to_owned();
            form.password = PASSWORD.to_owned();
            form.ticks.databases = vec!["shop".to_owned()];
            state.dialogs.create_user = Some(form);
            Some(Dialog::CreateUser(instance.to_owned()))
        }
        "2.5" => {
            state.dialogs.edit_access = Some(edit_access::Form {
                instance: instance.to_owned(),
                user: "shop".to_owned(),
                ticks: Ticks {
                    all: false,
                    databases: vec!["shop".to_owned(), "crm".to_owned()],
                },
            });
            Some(Dialog::EditAccess(instance.to_owned(), "shop".to_owned()))
        }
        "2.6" => {
            let mut form = reset_password::Form::new(instance, Some("shop"));
            form.password = PASSWORD.to_owned();
            state.dialogs.reset_password = Some(form);
            Some(Dialog::ResetPassword(
                instance.to_owned(),
                "shop".to_owned(),
            ))
        }
        "2.6r" => {
            // Not a design screen: Root password, with Recover root.
            let mut form = reset_password::Form::new(instance, None);
            form.password = PASSWORD.to_owned();
            state.dialogs.reset_password = Some(form);
            Some(Dialog::RootPassword(instance.to_owned()))
        }
        "2.8" => Some(Dialog::InstanceConfig(instance.to_owned())),
        "2.8d" => {
            // An unsaved edit, and two options changed outside the dialog meanwhile.
            let snapshot = snapshot("2.8d");
            if let Some(view) = snapshot
                .instances
                .iter()
                .find(|view| view.instance.name == instance)
            {
                // The dialog was opened before the two options changed elsewhere.
                let mut opened = view.clone();
                opened.instance.config.innodb_buffer_pool_size = "512M".to_owned();
                opened.instance.config.max_allowed_packet = "64M".to_owned();
                let mut form = instance_config::Form::new(&opened);
                form.max_connections = "500".to_owned();
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig(instance.to_owned()))
        }
        "2.9" => Some(Dialog::RemoveInstance(instance.to_owned())),
        "2.1p" => {
            state.databases.selected = Some("postgresql-18".to_owned());
            None
        }
        "2.8c" => {
            state.databases.selected = Some("postgresql-18".to_owned());
            Some(Dialog::InstanceConfig("postgresql-18".to_owned()))
        }
        "2.1m" | "2.1mb" => {
            state.databases.selected = Some("mongodb-8.0".to_owned());
            if screen == "2.1m" {
                state.databases.preview_env_tip = Some("shop".to_owned());
                // The backup of analytics asks whether to cancel it (design updates AL).
                state.databases.cancel_backup =
                    Some(("mongodb-8.0".to_owned(), "analytics".to_owned()));
            }
            None
        }
        "2.2m" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                engine: Engine::Mongodb,
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.1s" | "2.1sb" => {
            let search = "meilisearch-1.59";
            state.databases.selected = Some(search.to_owned());
            state.databases.indexes_asked = Some(search.to_owned());
            if screen == "2.1s" {
                state.databases.preview_env_tip = Some(search.to_owned());
            } else {
                state.databases.restore = Some(RestoreAsk {
                    instance: search.to_owned(),
                    dump: PathBuf::from(r"D:\PenDevo\data\backups\meilisearch-1.59")
                        .join("dump-2026-11-29-1012-manual.dump"),
                    what: "the dump of Nov 29, 10:12".to_owned(),
                    from_file: false,
                    backup_first: true,
                });
            }
            None
        }
        "2.2s" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                engine: Engine::Meilisearch,
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.8s" => {
            let search = "meilisearch-1.59";
            state.databases.selected = Some(search.to_owned());
            // The master key is being turned on, with a memory limit, and is not saved yet.
            let fixture = snapshot(screen);
            if let Some(view) = fixture
                .instances
                .iter()
                .find(|view| view.instance.name == search)
            {
                let mut form = instance_config::Form::new(view);
                form.master_key = true;
                form.max_indexing_memory = "2 GiB".to_owned();
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig(search.to_owned()))
        }
        "2.8m" => {
            state.databases.selected = Some("mongodb-8.0".to_owned());
            // Authentication is being turned on and is not saved yet.
            let fixture = snapshot(screen);
            if let Some(view) = fixture
                .instances
                .iter()
                .find(|view| view.instance.name == "mongodb-8.0")
            {
                let mut form = instance_config::Form::new(view);
                form.auth = true;
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig("mongodb-8.0".to_owned()))
        }
        "2.1g" => {
            // The pointer rests on MySQL 5.7: its line is hovered and shows its tooltip.
            state.databases.preview_hover = Some("mysql-5.7".to_owned());
            state.databases.preview_row_tip = Some("mysql-5.7".to_owned());
            None
        }
        "2.1gf" => {
            state.databases.filter = Some(Engine::Mysql);
            None
        }
        "2.8b" => {
            state.databases.selected = Some("redis".to_owned());
            Some(Dialog::InstanceConfig("redis".to_owned()))
        }
        "2.1bk" => {
            // Delete of a dropped database's backup waits for its confirmation.
            state.databases.backups = BackupsCardState {
                instance: Some(instance.to_owned()),
                confirm_delete: Some(
                    PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                        .join("blog_test-2026-11-23-1012-before-drop.sql.gz"),
                ),
                ..BackupsCardState::default()
            };
            None
        }
        "2.1bkf" => {
            // The date of shop in the Backups column was clicked.
            state.databases.backups = BackupsCardState {
                instance: Some(instance.to_owned()),
                filter: Some("shop".to_owned()),
                scroll_frames: 30,
                ..BackupsCardState::default()
            };
            None
        }
        "2.7b" => {
            // Restore on the Backups card: the third backup of shop is the source.
            let backup = PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                .join("shop-2026-11-27-1012.sql.gz");
            state.dialogs.import_database =
                Some(import_database::Form::restore(instance, "shop", &backup));
            Some(Dialog::ImportDatabase(
                instance.to_owned(),
                Some("shop".to_owned()),
            ))
        }
        "2.7c" | "2.7d" => {
            // Import clicked with Drop all tables ticked: the dialog asks first (design
            // updates AM); 2.7c backs up first, 2.7d does not.
            let mut form = import_database::Form::new(instance, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.backup_first = screen == "2.7c";
            form.confirm_drop = true;
            state.dialogs.import_database = Some(form);
            Some(Dialog::ImportDatabase(
                instance.to_owned(),
                Some("shop".to_owned()),
            ))
        }
        "2.7" => {
            let mut form = import_database::Form::new(instance, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.following = Some(import_database::Following {
                instance: instance.to_owned(),
                database: "shop".to_owned(),
                after: 6,
                seen: false,
                cancel_asked: false,
                close_when_asked: false,
            });
            state.dialogs.import_database = Some(form);
            Some(Dialog::ImportDatabase(
                instance.to_owned(),
                Some("shop".to_owned()),
            ))
        }
        _ => None,
    };
    state.dialog = dialog;
}

/// Opens the project page of a 1.3 screen and makes the unsaved edits it shows.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
pub(super) fn set_up_project_page(screen: &str, state: &mut UiState) {
    let (name, tab) = match screen {
        "1.3" | "1.3k" | "1.3x" | "1.3h" | "1.3h-switch" => ("joomla-demo", ProjectTab::Php),
        "1.3l" | "1.3m" => ("shop-next", ProjectTab::Logs),
        "1.3b" => ("joomla-demo", ProjectTab::Runtime),
        "1.3c" => ("shop-next", ProjectTab::Runtime),
        "1.3d" => ("shop-next", ProjectTab::Logs),
        "1.3e" => ("shop-api", ProjectTab::Logs),
        "1.3f" => ("docs-vite", ProjectTab::Behaviour),
        "1.3i" => ("legacy-site", ProjectTab::Runtime),
        "1.3j" | "1.3js" => ("joomla-demo", ProjectTab::Runtime),
        _ => ("docs-vite", ProjectTab::Logs),
    };
    state.navigate(Page::Project(id(name), tab));
    let snapshot = snapshot(screen);
    let Some(view) = snapshot.projects.iter().find(|view| view.name() == name) else {
        return;
    };
    // 1.3k: the page was opened before the pendevo command changed the project.
    let mut opened = view.clone();
    if screen == "1.3k" {
        if let Runtime::Php(runtime) = &mut opened.project.runtime {
            runtime.php = "8.3.28".to_owned();
        }
        opened.project.php.memory_limit = Some("512M".to_owned());
    }
    state.project.sync(&opened, &snapshot.components);
    let Some(draft) = state.project.draft.as_mut() else {
        return;
    };
    match screen {
        "1.3" | "1.3k" => {
            draft.php.upload_max_filesize = Some("256M".to_owned());
            draft.php.max_input_vars = Some(5000);
            draft.php.date_timezone = Some("Asia/Ho_Chi_Minh".to_owned());
        }
        "1.3b" => {
            if let Runtime::Php(php) = &mut draft.runtime {
                php.web_server = WebServer {
                    kind: WebServerKind::Nginx,
                    version: "1.30.8".to_owned(),
                };
            }
        }
        "1.3c" => {
            if let Runtime::Js(js) = &mut draft.runtime {
                js.version = "24.11.0".to_owned();
            }
        }
        "1.3f" => draft.behaviour.run_in = RunIn::TerminalWindow,
        // Not a design screen: the PHP tab after PHP 7.4 was picked in Runtime, unsaved.
        "1.3h-switch" => {
            draft.php.extensions.insert("redis".to_owned(), true);
            if let Runtime::Php(php) = &mut draft.runtime {
                php.php = "7.4.33".to_owned();
            }
        }
        "1.3h" => {
            draft.php.upload_max_filesize = Some("256M".to_owned());
            draft.php.max_input_vars = Some(5000);
            draft.php.date_timezone = Some("Asia/Ho_Chi_Minh".to_owned());
            draft.php.extensions.insert("redis".to_owned(), true);
            draft.php.extensions.insert("ftp".to_owned(), false);
        }
        _ => {}
    }
    if screen == "1.3k" {
        // The real project changed while the PHP tab has unsaved edits: the band lists it.
        state.project.sync(view, &snapshot.components);
    }
}
