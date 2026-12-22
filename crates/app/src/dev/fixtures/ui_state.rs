//! The UI state of each screen: the page, an open dialog and its unsaved edits.

use std::path::PathBuf;

use pendevo_core::builds::Arch;
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::instance::Engine;
use pendevo_core::project::{ProjectId, RunIn, Runtime, Template, UrlRewriting, WebServer};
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
use crate::ui::pages::databases::connection::StripTip;
use crate::ui::pages::databases::search::RestoreAsk;
use crate::ui::pages::settings::{self, SettingsTab};

/// Puts the UI in the state a screen shows: the page, an open dialog or popup.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
pub fn set_up(screen: &str, state: &mut UiState) {
    set_up_projects_list(screen, state);
    if screen.starts_with("1.3") {
        set_up_project_page(screen, state);
    }
    if screen.starts_with("2.") {
        set_up_databases(screen, state);
    }
    set_up_new_project(screen, state);
    set_up_components(screen, state);
    set_up_settings(screen, state);
    set_up_other_dialogs(screen, state);
    // Not a design screen: the tray menu over the Projects page (roadmap 23.7a).
    state.preview_tray_menu = screen == "tray";
    for (screens, names) in OPEN_ROWS {
        if screens.contains(&screen) {
            for name in *names {
                state.projects.open_rows.insert(id(name), true);
            }
        }
    }
}

/// The project rows that are open (show their details) on each Projects list screen.
const OPEN_ROWS: &[(&[&str], &[&str])] = &[
    (&["1.1o"], &["shop-next", "landing-nuxt"]),
    (&["1.1m"], &["wp-test", "blog-wp"]),
    (&["1.1f"], &["joomla-demo", "shop-api"]),
    // The user guide's front-page picture: one row open shows a project's parts.
    (&["1.1fh"], &["shop-api"]),
];

/// Sets the Projects list of a screen: the pointer, the filters, the sort, the row menu and
/// the closing state.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
fn set_up_projects_list(screen: &str, state: &mut UiState) {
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
        "1.1n" => {
            // Running only, so shop-api's open row is above the fold.
            state.projects.preview_terminal_tip = Some(id("joomla-demo"));
            state.projects.view.status = StatusTab::Running;
        }
        // The pointer rests on crm-laravel's needs-a-look mark: its tooltip shows.
        "1.1t" => state.projects.preview_problem_tip = Some(id("crm-laravel")),
        // The pointer rests on the New tag of api-2: its tooltip shows.
        "1.1u" => state.projects.preview_new_tip = Some(id("api-2")),
        // The pointer rests on Start of wp-test: Start opens the browser too (1.1v).
        "1.1v" => state.projects.preview_start_tip = Some(id("wp-test")),
        // The pointer rests on the domain of wp-test, a link (1.1w).
        "1.1w" => state.projects.preview_domain_tip = Some(id("wp-test")),
        // The pointer rests on Open of the starting shop-next (1.1x) or on Restart of the
        // crashed one (1.1y).
        "1.1x" => {
            view.sort = ProjectSort::LastStarted;
            state.projects.preview_start_tip = Some(id("shop-next"));
        }
        "1.1y" => state.projects.preview_start_tip = Some(id("shop-next")),
        "1.1i" | "1.1r" | "1.1s" => {
            // Running only, so shop-api's open row is above the fold.
            state.projects.open_rows.insert(id("shop-api"), true);
            state.projects.view.status = StatusTab::Running;
            if screen == "1.1r" {
                // Copy link was clicked: its popup with the QR code is open.
                state.projects.share_qr = Some(crate::ui::widgets::share_qr::OpenShareQr {
                    project: id("shop-api"),
                    url: "https://shop-api.example.com".to_owned(),
                });
            }
        }
        _ => {}
    }
    if screen != "1.1" {
        state.projects.view_loaded = true;
    }
}

/// Opens New project with the form of a 1.4 screen.
///
/// * `screen` - the screen number; screens other than 1.4 to 1.4g get nothing.
/// * `state` - the UI state to change.
fn set_up_new_project(screen: &str, state: &mut UiState) {
    let form = match screen {
        "1.4" => named_form(Template::Joomla, "joomla-demo-2"),
        "1.4c" | "1.4d" | "1.4ds" | "1.4e" => {
            let mut form = named_form(Template::Joomla, "joomla-demo-2");
            if screen == "1.4d" {
                form.start_with = vec!["mysql-8.4".to_owned(), "redis-8.10".to_owned()];
                form.start_with_edited = true;
            }
            if screen == "1.4ds" {
                form.start_with = vec!["mysql-8.4".to_owned(), "meilisearch-1.59".to_owned()];
                form.start_with_edited = true;
            }
            form.start_with_open = screen != "1.4c";
            form
        }
        "1.4f" | "1.4g" => {
            let (template, name) = if screen == "1.4f" {
                (Template::Laravel, "crm-app")
            } else {
                (Template::Blank, "api-php")
            };
            let mut form = named_form(template, name);
            form.php = build_id(&snapshot(screen), ComponentKind::Php, "8.4.15");
            form
        }
        "1.4b" => {
            let mut form = named_form(Template::Blank, "landing");
            form.runtime = new_project::RuntimeKind::Node;
            form
        }
        // Not design screens: one per template the guide shows (roadmap 23.7a).
        "1.4wp" => named_form(Template::WordPress, "blog"),
        "1.4nx" => named_form(Template::NextJs, "store-next"),
        "1.4nu" => named_form(Template::Nuxt, "promo-nuxt"),
        "1.4vi" => named_form(Template::Vite, "app-vite"),
        "1.4ex" => {
            // A folder picked outside the projects folder, already looked at, so the preview
            // never reads the disk.
            let folder = r"D:\Sites\old-shop".to_owned();
            let mut form = new_project::Form::new(Template::Existing);
            form.folder = folder.clone();
            form.folder_edited = true;
            form.examined = Some((
                folder,
                Some(pendevo_core::templates::choices::FolderKind::Php {
                    package_json: false,
                }),
            ));
            form
        }
        _ => return,
    };
    state.dialog = Some(Dialog::NewProject);
    state.dialogs.new_project = Some(form);
}

/// Returns a New project form whose name was typed in.
///
/// * `template` - the template picked.
/// * `name` - the name typed.
///
/// Returns the form.
fn named_form(template: Template, name: &str) -> new_project::Form {
    let mut form = new_project::Form::new(template);
    form.name = name.to_owned();
    form.name_edited = true;
    form
}

/// Opens the Components page, and Install component, of a 3.2 or 3.3 screen.
///
/// * `screen` - the screen number; other screens get nothing.
/// * `state` - the UI state to change.
fn set_up_components(screen: &str, state: &mut UiState) {
    let tab = match screen {
        "3.2" | "3.2c" | "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling" => ComponentKind::Php,
        "3.2a" => ComponentKind::Adminer,
        "3.2g" => ComponentKind::Git,
        "3.2d" => ComponentKind::Mariadb,
        "3.3d" => ComponentKind::Node,
        _ => return,
    };
    state.navigate(Page::Components);
    state.components.tab = Some(tab);
    match screen {
        "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling" => {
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
            state.dialog = Some(Dialog::InstallComponent(Some(ComponentKind::Node)));
            state.dialogs.install_component =
                Some(install_component::Form::new(ComponentKind::Node));
        }
        _ => {}
    }
}

/// Opens the Settings page of a 4.x screen (and of the Settings screens with no design file),
/// with its tab, unsaved edits and dialog.
///
/// * `screen` - the screen number; other screens get nothing.
/// * `state` - the UI state to change.
fn set_up_settings(screen: &str, state: &mut UiState) {
    match screen {
        "4.1" | "4.1f" | "4.1g" | "4.1h" | "4.1i" | "4.1l" | "4.1w" => {
            state.navigate(Page::Settings)
        }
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
        "4.1c" | "4.1j" | "4.1k" | "4.1m" | "4.1o" | "https" | "sharing" | "dns" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
        }
        "4.1n" => {
            // A real top-level domain typed in the Domain suffix (design updates BH.5).
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
            let snapshot = snapshot("4.1n");
            let mut form = settings::Form::from_settings(&snapshot.settings, &snapshot);
            form.domain_suffix = ".dev".to_owned();
            state.settings.form = Some(form);
            state.settings.baseline = Some(snapshot.settings);
        }
        "4.3" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
            state.dialog = Some(Dialog::RenewHttps);
        }
        "4.4" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
            state.dialog = Some(Dialog::DisconnectCloudflare);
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
        "orphans" => {
            state.navigate(Page::Settings);
            state.dialog = Some(Dialog::Orphans);
        }
        "suffix" => {
            state.navigate(Page::Settings);
            state.settings.tab = SettingsTab::WebAndDomains;
            let mut settings = snapshot("suffix").settings;
            settings.proxy.domain_suffix = "test".to_owned();
            state.dialog = Some(Dialog::ChangeSuffix(Box::new(settings)));
        }
        _ => {}
    }
}

/// Opens the page or dialog of the remaining screens: project dialogs, Services, Terminal
/// PATH, quit and the first start.
///
/// * `screen` - the screen number; other screens get nothing.
/// * `state` - the UI state to change.
fn set_up_other_dialogs(screen: &str, state: &mut UiState) {
    match screen {
        "1.5" => state.dialog = Some(Dialog::OnStart(id("joomla-demo"))),
        "1.6b" | "1.6c" => state.dialog = Some(Dialog::DeleteProject(id("invoice-app"))),
        "1.6d" => state.dialog = Some(Dialog::DeleteProject(id("legacy-site"))),
        "1.7" => state.dialog = Some(Dialog::DuplicateProject(id("shop-api"))),
        "1.8" => state.dialog = Some(Dialog::ShareProject(id("shop-api"))),
        "1.8b" | "share-setup" => state.dialog = Some(Dialog::ShareProject(id("blog-wp"))),
        "3.1" => state.navigate(Page::Services),
        "3.1b" => {
            state.navigate(Page::Services);
            state.mailpit_build_open = true;
        }
        "3.4" => {
            state.navigate(Page::Services);
            state.dialog = Some(Dialog::ServiceLog(ServiceLog::Proxy));
        }
        "5.1" | "5.1g" | "5.1h" | "5.1n" | "5.1p" | "5.1q" => state.navigate(Page::TerminalPath),
        "quit" | "quit-long" => {
            state.dialog = Some(Dialog::ConfirmQuit);
            state.tray_available = true;
        }
        "0.1c" => state.proxy_quit_warning = true,
        // Not a design screen: 0.1b after Cancel was clicked (design updates U).
        "0.1b-cancelling" => state.cancelling.remember(3),
        _ => {}
    }
}

/// The password the database dialogs show, the one of the designs instead of a random one.
const PASSWORD: &str = "kq8-Vt2r-Xw9p-4mZ";

/// The instance most Databases screens show.
const MYSQL: &str = "mysql-8.4";

/// Opens the Databases page and the dialog of a 2.x screen, with the passwords of the
/// designs instead of random ones.
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
fn set_up_databases(screen: &str, state: &mut UiState) {
    state.navigate(Page::Databases);
    state.databases.selected = Some(MYSQL.to_owned());
    state.dialog = match screen {
        "2.1dd" | "2.1du" | "2.2" | "2.3" | "2.4" | "2.5" | "2.6" | "2.6r" | "2.8" | "2.8d"
        | "2.9" => mysql_dialog(screen, state),
        "2.7" | "2.7b" | "2.7bg" | "2.7br" | "2.7c" | "2.7d" | "2.7e" | "2.7f" | "2.7rp" => {
            import_dialog(screen, state)
        }
        "2.1bk" | "2.1bkf" => {
            backups_card(screen, state);
            None
        }
        "2.1g" | "2.1gf" | "2.8b" | "2.1p" | "2.8c" => other_instance(screen, state),
        "2.4p" | "2.4pa" | "2.5p" => postgresql_user_dialog(screen, state),
        "2.1m" | "2.1mb" | "2.2m" | "2.8m" => mongodb_screen(screen, state),
        "2.1s" | "2.1sb" | "2.2s" | "2.8s" => meilisearch_screen(screen, state),
        "2.1c" | "2.1cb" | "2.1cm" | "2.1cr" | "2.1cs" | "2.1ct" | "2.1cu" => {
            connection_strip_screen(screen, state);
            None
        }
        "2.1i" | "2.1ig" | "2.1id" | "2.1ir" => {
            instance_name_screen(screen, state);
            None
        }
        _ => None,
    };
}

/// Sets the connection strip screens (design updates BD): the selected instance and the
/// strip tooltip each shows, and the cards scrolled down in 2.1cb.
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
fn connection_strip_screen(screen: &str, state: &mut UiState) {
    let search = "meilisearch-1.59";
    let (selected, tip) = match screen {
        "2.1cb" => (MYSQL, None),
        "2.1cm" => ("mongodb-8.0", Some(StripTip::Compass)),
        "2.1cr" => ("redis", None),
        "2.1cs" => (search, None),
        "2.1ct" => (search, Some(StripTip::KeyOff)),
        "2.1cu" => (search, Some(StripTip::KeyMenu)),
        _ => (MYSQL, None),
    };
    state.databases.selected = Some(selected.to_owned());
    state.databases.preview_strip_tip = tip;
    if selected == search {
        state.databases.indexes_asked = Some(search.to_owned());
    }
    if screen == "2.1cu" {
        state.databases.key_menu = Some(search.to_owned());
    }
    if screen == "2.1cs" {
        state.databases.preview_env_tip = Some(search.to_owned());
    }
    if screen == "2.1cb" {
        state.databases.preview_scroll = Some(300.0);
    }
}

/// Sets the instance name screens (design updates BZ): the selected instance, the line of
/// old-customer-website-copy hovered with its tooltip (2.1ig) and the Copy menu of shop open
/// (2.1id).
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
fn instance_name_screen(screen: &str, state: &mut UiState) {
    let selected = if screen == "2.1ir" {
        "shop-cache"
    } else {
        "shop-db"
    };
    state.databases.selected = Some(selected.to_owned());
    if screen == "2.1ig" {
        let hovered = "old-customer-website-copy";
        state.databases.preview_hover = Some(hovered.to_owned());
        state.databases.preview_row_tip = Some(hovered.to_owned());
    }
    if screen == "2.1id" {
        state.databases.row_menu = Some((selected.to_owned(), "shop".to_owned()));
        state.databases.preview_menu_highlight = true;
    }
}

/// Opens the dialogs of the MySQL 8.4 instance: Add instance, Create database, Create user,
/// Edit access, the password dialogs, Instance config and Remove instance.
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
///
/// Returns the dialog to open.
fn mysql_dialog(screen: &str, state: &mut UiState) -> Option<Dialog> {
    match screen {
        "2.2" => {
            state.dialogs.add_instance = Some(add_instance::Form {
                version: "8.0.46".to_owned(),
                ..add_instance::Form::default()
            });
            Some(Dialog::AddInstance)
        }
        "2.3" => {
            let mut form = create_database::Form::new(MYSQL);
            form.name = "crm".to_owned();
            form.user = "crm".to_owned();
            form.password = PASSWORD.to_owned();
            state.dialogs.create_database = Some(form);
            Some(Dialog::CreateDatabase(MYSQL.to_owned()))
        }
        "2.4" => {
            let mut form = create_user::Form::new(MYSQL);
            form.name = "shop".to_owned();
            form.password = PASSWORD.to_owned();
            form.ticks.databases = vec!["shop".to_owned()];
            state.dialogs.create_user = Some(form);
            Some(Dialog::CreateUser(MYSQL.to_owned()))
        }
        "2.5" => {
            state.dialogs.edit_access = Some(edit_access::Form {
                instance: MYSQL.to_owned(),
                user: "shop".to_owned(),
                ticks: Ticks {
                    all: false,
                    databases: vec!["shop".to_owned(), "crm".to_owned()],
                },
                base: pendevo_core::databases::admin::Access::Databases(vec![
                    "shop".to_owned(),
                    "old_test".to_owned(),
                ]),
            });
            Some(Dialog::EditAccess(MYSQL.to_owned(), "shop".to_owned()))
        }
        "2.6" => {
            let mut form = reset_password::Form::new(MYSQL, Some("shop"));
            form.password = PASSWORD.to_owned();
            state.dialogs.reset_password = Some(form);
            Some(Dialog::ResetPassword(MYSQL.to_owned(), "shop".to_owned()))
        }
        "2.6r" => {
            // Not a design screen: Root password, with Recover root.
            let mut form = reset_password::Form::new(MYSQL, None);
            form.password = PASSWORD.to_owned();
            state.dialogs.reset_password = Some(form);
            Some(Dialog::RootPassword(MYSQL.to_owned()))
        }
        "2.8" => Some(Dialog::InstanceConfig(MYSQL.to_owned())),
        "2.8d" => {
            // An unsaved edit, and two options changed outside the dialog meanwhile.
            let snapshot = snapshot("2.8d");
            if let Some(view) = snapshot
                .instances
                .iter()
                .find(|view| view.instance.name == MYSQL)
            {
                // The dialog was opened before the two options changed elsewhere.
                let mut opened = view.clone();
                opened.instance.config.innodb_buffer_pool_size = "512M".to_owned();
                opened.instance.config.max_allowed_packet = "64M".to_owned();
                let mut form = instance_config::Form::new(&opened);
                form.max_connections = "500".to_owned();
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig(MYSQL.to_owned()))
        }
        "2.9" => Some(Dialog::RemoveInstance(MYSQL.to_owned())),
        // Not a design screen: Drop database, which makes no backup (roadmap 42.6a).
        "2.1dd" => Some(Dialog::DropDatabase(MYSQL.to_owned(), "shop".to_owned())),
        // Not a design screen: Delete user on the shop row.
        "2.1du" => Some(Dialog::DeleteUser(MYSQL.to_owned(), "shop".to_owned())),
        _ => None,
    }
}

/// Opens Import database into shop of MySQL 8.4: a restore from the Backups card (2.7b),
/// the Drop all tables question (2.7c, 2.7d), Import as with users (2.7e) and without (2.7f),
/// or an import running (2.7).
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
///
/// Returns the dialog to open.
fn import_dialog(screen: &str, state: &mut UiState) -> Option<Dialog> {
    let form = match screen {
        "2.7b" => {
            // Restore on the Backups card: the third backup of shop is the source.
            let backup = PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                .join("shop-2026-11-27-1012.sql.gz");
            import_database::Form::restore(MYSQL, "shop", &backup)
        }
        "2.7bg" => {
            // Restore of a backup deleted since: Restore is greyed with a line saying so,
            // never another backup in its place (roadmap 42.4).
            let backup = PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                .join("shop-2026-11-20-0915.sql.gz");
            import_database::Form::restore(MYSQL, "shop", &backup)
        }
        "2.7br" => {
            // Not a design screen: Restore with Drop all tables unticked asks first too
            // (roadmap 42.6).
            let backup = PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                .join("shop-2026-11-27-1012.sql.gz");
            let mut form = import_database::Form::restore(MYSQL, "shop", &backup);
            form.drop_tables = false;
            form.confirm_drop = true;
            form
        }
        "2.7c" | "2.7d" | "2.7rp" => {
            // Import clicked with Drop all tables ticked: the dialog asks first (design
            // updates AM); 2.7c backs up first, 2.7d does not; 2.7rp is 2.7c with a running
            // project that starts with mysql-8.4 (roadmap 42.7).
            let mut form = import_database::Form::new(MYSQL, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.backup_first = screen != "2.7d";
            form.confirm_drop = true;
            form.scroll_to_warning = screen == "2.7rp";
            form
        }
        "2.7e" | "2.7f" => {
            // Import as (design updates BE): two users can open shop (2.7e), or none (2.7f).
            let mut form = import_database::Form::new(MYSQL, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.drop_tables = false;
            if screen == "2.7e" {
                form.user = "shop_user".to_owned();
            }
            form
        }
        "2.7" => {
            let mut form = import_database::Form::new(MYSQL, Some("shop"));
            form.path = r"C:\Users\you\Downloads\shop-live-2026-11-28.sql.gz".to_owned();
            form.following = Some(import_database::Following {
                instance: MYSQL.to_owned(),
                database: "shop".to_owned(),
                after: 6,
                seen: false,
                cancel_asked: false,
                close_when_asked: false,
            });
            form
        }
        _ => return None,
    };
    state.dialogs.import_database = Some(form);
    Some(Dialog::ImportDatabase(
        MYSQL.to_owned(),
        Some("shop".to_owned()),
    ))
}

/// Sets the Backups card of MySQL 8.4: a Delete waiting for its confirmation (2.1bk), or the
/// list filtered to shop (2.1bkf).
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
fn backups_card(screen: &str, state: &mut UiState) {
    state.databases.backups = if screen == "2.1bk" {
        // Delete of a dropped database's backup waits for its confirmation.
        BackupsCardState {
            instance: Some(MYSQL.to_owned()),
            confirm_delete: Some(
                PathBuf::from(r"D:\PenDevo\data\backups\mysql-8.4")
                    .join("blog_test-2026-11-23-1012-before-drop.sql.gz"),
            ),
            ..BackupsCardState::default()
        }
    } else {
        // The date of shop in the Backups column was clicked.
        BackupsCardState {
            instance: Some(MYSQL.to_owned()),
            filter: Some("shop".to_owned()),
            scroll_frames: 30,
            ..BackupsCardState::default()
        }
    };
}

/// Sets the screens of the instance list, Redis and PostgreSQL: the hovered line (2.1g), the
/// MySQL filter (2.1gf), Redis's Instance config (2.8b) and PostgreSQL 18 (2.1p, 2.8c).
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
///
/// Returns the dialog to open.
fn other_instance(screen: &str, state: &mut UiState) -> Option<Dialog> {
    match screen {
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
        "2.1p" => {
            state.databases.selected = Some("postgresql-18".to_owned());
            None
        }
        "2.8c" => {
            state.databases.selected = Some("postgresql-18".to_owned());
            Some(Dialog::InstanceConfig("postgresql-18".to_owned()))
        }
        _ => None,
    }
}

/// Opens Create user (2.4p some databases, 2.4pa All databases) and Edit access (2.5p) on the
/// PostgreSQL 18 instance.
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
///
/// Returns the dialog to open.
fn postgresql_user_dialog(screen: &str, state: &mut UiState) -> Option<Dialog> {
    let instance = "postgresql-18";
    state.databases.selected = Some(instance.to_owned());
    if screen == "2.5p" {
        state.dialogs.edit_access = Some(edit_access::Form {
            instance: instance.to_owned(),
            user: "shop".to_owned(),
            ticks: Ticks {
                all: false,
                databases: vec!["shop".to_owned(), "analytics".to_owned()],
            },
            base: pendevo_core::databases::admin::Access::Databases(vec![
                "shop".to_owned(),
                "old_test".to_owned(),
            ]),
        });
        return Some(Dialog::EditAccess(instance.to_owned(), "shop".to_owned()));
    }
    let mut form = create_user::Form::new(instance);
    form.password = PASSWORD.to_owned();
    if screen == "2.4pa" {
        form.name = "dev".to_owned();
        form.ticks.all = true;
    } else {
        form.name = "shop".to_owned();
        form.ticks.databases = vec!["shop".to_owned()];
    }
    state.dialogs.create_user = Some(form);
    Some(Dialog::CreateUser(instance.to_owned()))
}

/// Sets the MongoDB screens: the instance page (2.1m, 2.1mb), Add instance (2.2m) and
/// Instance config with Authentication being turned on (2.8m).
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
///
/// Returns the dialog to open.
fn mongodb_screen(screen: &str, state: &mut UiState) -> Option<Dialog> {
    let mongodb = "mongodb-8.0";
    match screen {
        "2.1m" | "2.1mb" => {
            state.databases.selected = Some(mongodb.to_owned());
            if screen == "2.1m" {
                // The backup of analytics asks whether to cancel it (design updates AL).
                state.databases.cancel_backup = Some((mongodb.to_owned(), "analytics".to_owned()));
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
        "2.8m" => {
            state.databases.selected = Some(mongodb.to_owned());
            // Authentication is being turned on and is not saved yet.
            let fixture = snapshot(screen);
            if let Some(view) = fixture
                .instances
                .iter()
                .find(|view| view.instance.name == mongodb)
            {
                let mut form = instance_config::Form::new(view);
                form.auth = true;
                state.dialogs.instance_config = Some(form);
            }
            Some(Dialog::InstanceConfig(mongodb.to_owned()))
        }
        _ => None,
    }
}

/// Sets the Meilisearch screens: the instance page with its env tip (2.1s) or a Restore
/// question (2.1sb), Add instance (2.2s) and Instance config with the master key being
/// turned on (2.8s).
///
/// * `screen` - the screen number.
/// * `state` - the UI state.
///
/// Returns the dialog to open.
fn meilisearch_screen(screen: &str, state: &mut UiState) -> Option<Dialog> {
    let search = "meilisearch-1.59";
    match screen {
        "2.1s" | "2.1sb" => {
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
        _ => None,
    }
}

/// Opens the project page of a 1.3 screen and makes the unsaved edits it shows.
///
/// * `screen` - the screen number.
/// * `state` - the UI state to change.
pub(super) fn set_up_project_page(screen: &str, state: &mut UiState) {
    let (name, tab) = match screen {
        "1.3" | "1.3k" | "1.3x" | "1.3h" | "1.3h-switch" | "1.3r" | "1.3s" => {
            ("joomla-demo", ProjectTab::Php)
        }
        "1.3t" => (super::project_page::LONG_NAME, ProjectTab::Php),
        "1.3l" | "1.3m" => ("shop-next", ProjectTab::Logs),
        "1.3b" => ("joomla-demo", ProjectTab::Runtime),
        "1.3c" => ("shop-next", ProjectTab::Runtime),
        "1.3d" | "1.3u" => ("shop-next", ProjectTab::Logs),
        "1.3e" | "1.3er" | "1.3n" => ("shop-api", ProjectTab::Logs),
        "1.3f" => ("docs-vite", ProjectTab::Behaviour),
        "1.3i" => ("legacy-site", ProjectTab::Runtime),
        "1.3j" | "1.3js" => ("joomla-demo", ProjectTab::Runtime),
        "1.3o" | "1.3p" => ("crm-laravel", ProjectTab::Php),
        "1.3pb" => ("shop-next", ProjectTab::Runtime),
        "1.3q" => ("crm-laravel", ProjectTab::Proxy),
        "1.3qb" => ("tasks-api", ProjectTab::Proxy),
        "1.3qc" => ("blog-wp", ProjectTab::Proxy),
        "1.3v" => ("blog-wp", ProjectTab::Behaviour),
        "1.3vb" => ("joomla-demo", ProjectTab::Behaviour),
        "1.3-good-to-know" | "1.3-good-to-know-dialog" => ("landing-nuxt", ProjectTab::Runtime),
        _ => ("docs-vite", ProjectTab::Logs),
    };
    state.navigate(Page::Project(id(name), tab));
    match screen {
        // The pointer rests on Start (1.3r), Restart (1.3u) or the domain (1.3s, 1.3t).
        "1.3r" | "1.3u" => state.projects.preview_start_tip = Some(id(name)),
        "1.3s" | "1.3t" => state.projects.preview_domain_tip = Some(id(name)),
        _ => {}
    }
    if matches!(screen, "1.3p" | "1.3pb" | "1.3-good-to-know-dialog") {
        // Details was clicked.
        state.dialog = Some(Dialog::ProjectProblems(id(name)));
    }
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
    state
        .project
        .sync(&opened, &snapshot.components, &snapshot.saves);
    let Some(draft) = state.project.draft.as_mut() else {
        return;
    };
    match screen {
        "1.3" | "1.3k" | "1.3r" | "1.3s" | "1.3t" => {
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
        "1.3qb" => draft.url_rewriting = UrlRewriting::FrontController,
        // The switch was just turned on; the saved setting is off.
        "1.3vb" => draft.behaviour.live_reload = true,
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
        state
            .project
            .sync(view, &snapshot.components, &snapshot.saves);
    }
}
