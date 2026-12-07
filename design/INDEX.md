# PenDevo design screens

One HTML file per screen, drawn at the window's minimum size (1100×640 logical points; 1.1f at 1600×900).
Each screen's written description is in the spec under **Screen designs → <number>**.

| Screen | Title | File | Size | Drawn by (crates/app/src/ui/…) |
|---|---|---|---|---|
| 0.1 | Install the Web proxy, asked at start (no Nginx build) | [`screens/0.1-install-proxy.html`](screens/0.1-install-proxy.html) | 1100×640 | `crates/app/src/ui/dialogs/install_proxy.rs` |
| 0.1b | Install the Web proxy · downloading | [`screens/0.1b-install-proxy-downloading.html`](screens/0.1b-install-proxy-downloading.html) | 1100×640 | `crates/app/src/ui/dialogs/install_proxy.rs` |
| 0.1c | Install the Web proxy · the warning on Quit PenDevo | [`screens/0.1c-install-proxy-quit.html`](screens/0.1c-install-proxy-quit.html) | 1100×640 | `crates/app/src/ui/dialogs/install_proxy.rs` |
| 1.1 | Projects | [`screens/1.1-projects.html`](screens/1.1-projects.html) | 1100×640 | `crates/app/src/ui/pages/projects/list.rs`, `row.rs` |
| 1.1b | Projects · Node project starting (reinstall after Node change) | [`screens/1.1b-projects-starting.html`](screens/1.1b-projects-starting.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs` |
| 1.1c | Projects · filtered (Running + PHP) | [`screens/1.1c-projects-filtered.html`](screens/1.1c-projects-filtered.html) | 1100×640 | `crates/app/src/ui/pages/projects/filter.rs`, `widgets/chip_row.rs` |
| 1.1d | Projects · Filter popup | [`screens/1.1d-projects-filter-popup.html`](screens/1.1d-projects-filter-popup.html) | 1100×640 | `crates/app/src/ui/pages/projects/filter.rs`, `widgets/popup.rs` |
| 1.1e | Projects · many filters, chip row wraps to two lines | [`screens/1.1e-projects-many-filters.html`](screens/1.1e-projects-many-filters.html) | 1100×640 | `crates/app/src/ui/pages/projects/filter.rs`, `widgets/chip_row.rs` |
| 1.1f | Projects · maximised 1600×900, extra Port and On start columns | [`screens/1.1f-projects-maximised.html`](screens/1.1f-projects-maximised.html) | 1600×900 | `crates/app/src/ui/pages/projects/list.rs`, `widgets/list_columns.rs` |
| 1.1g | Projects · Blank projects: not set up, suggested command, running in a terminal | [`screens/1.1g-projects-blank-states.html`](screens/1.1g-projects-blank-states.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs`, `widgets/suggestion_bar.rs` |
| 1.1h | Projects · first run, install the basics | [`screens/1.1h-projects-first-run.html`](screens/1.1h-projects-first-run.html) | 1100×640 | `crates/app/src/ui/pages/projects/first_run.rs`, `widgets/empty_state.rs` |
| 1.1i | Projects · a shared project, its row open | [`screens/1.1i-projects-shared.html`](screens/1.1i-projects-shared.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs` |
| 1.1j | Projects · loading at start, reading projects | [`screens/1.1j-projects-loading.html`](screens/1.1j-projects-loading.html) | 1100×640 | `crates/app/src/ui/pages/projects/loading.rs`, `sidebar.rs` |
| 1.1k | Projects · loading at start, scanning bin | [`screens/1.1k-projects-loading-bin.html`](screens/1.1k-projects-loading-bin.html) | 1100×640 | `crates/app/src/ui/pages/projects/loading.rs`, `sidebar.rs` |
| 1.1l | Projects · builds deleted from bin: PHP missing (Install), Apache missing and not in the catalog (Install greyed) | [`screens/1.1l-projects-missing-build.html`](screens/1.1l-projects-missing-build.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs`, `widgets/missing_build.rs` |
| 1.1m | Projects · waiting for a linked database instance (blog-wp), and a linked instance that did not start (wp-test) | [`screens/1.1m-projects-start-with.html`](screens/1.1m-projects-start-with.html) | 1100×720 | `crates/app/src/ui/pages/projects/row.rs` |
| 1.1n | Projects · a terminal icon left of Share on running PHP rows (tooltip shown), a Laravel row open with the stale `public/hot` warning | [`screens/1.1n-projects-terminal-hot.html`](screens/1.1n-projects-terminal-hot.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs`, `widgets/list_columns.rs` |
| 1.1o | Projects · Starting until the URL answers HTTP (shop-next), and a started project that gave no HTTP answer in time and runs on with a warning (landing-nuxt) | [`screens/1.1o-projects-http-wait.html`](screens/1.1o-projects-http-wait.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs` |
| 1.1p | Projects · Update available at the bottom of the sidebar | [`screens/1.1p-projects-update-available.html`](screens/1.1p-projects-update-available.html) | 1100×640 | `crates/app/src/ui/sidebar.rs` |
| 1.1q | Projects · PenDevo over 6 months old, the notice at the top | [`screens/1.1q-projects-old-build.html`](screens/1.1q-projects-old-build.html) | 1100×640 | `crates/app/src/ui/widgets/old_build_notice.rs`, `pages/projects/list.rs` |
| 1.1r | Projects · a shared project, the Copy link popup with the QR code | [`screens/1.1r-projects-share-qr.html`](screens/1.1r-projects-share-qr.html) | 1100×840 | `crates/app/src/ui/widgets/share_qr.rs`, `pages/projects/row.rs` |
| 1.1s | Projects · a quick link that does not reach the project yet (amber Not reachable yet) | [`screens/1.1s-projects-share-not-reachable.html`](screens/1.1s-projects-share-not-reachable.html) | 1100×640 | `crates/app/src/ui/pages/projects/row.rs` |
| 1.2 | Project ··· menu | [`screens/1.2-project-menu.html`](screens/1.2-project-menu.html) | 1100×640 | `crates/app/src/ui/widgets/project_menu.rs`, `widgets/popup.rs` |
| 1.2b | Project ··· menu · row near the bottom, opens upward | [`screens/1.2b-project-menu-upward.html`](screens/1.2b-project-menu-upward.html) | 1100×640 | `crates/app/src/ui/widgets/project_menu.rs`, `widgets/popup.rs` |
| 1.3 | Project page | [`screens/1.3-project-php.html`](screens/1.3-project-php.html) | 1100×640 | `crates/app/src/ui/pages/project/header.rs`, `php.rs` |
| 1.3h | Project page · PHP tab with Extensions (PECL install running) | [`screens/1.3h-project-php-extensions.html`](screens/1.3h-project-php-extensions.html) | 1100×1250 | `crates/app/src/ui/pages/project/php.rs` |
| 1.3b | Project page · Runtime, switching web server | [`screens/1.3b-project-runtime.html`](screens/1.3b-project-runtime.html) | 1100×640 | `crates/app/src/ui/pages/project/runtime.rs` |
| 1.3c | Project page · Runtime of a Node project | [`screens/1.3c-project-runtime-node.html`](screens/1.3c-project-runtime-node.html) | 1100×640 | `crates/app/src/ui/pages/project/runtime.rs` |
| 1.3d | Project page · Logs tab (shop-next crashed) | [`screens/1.3d-project-logs.html`](screens/1.3d-project-logs.html) | 1100×640 | `crates/app/src/ui/pages/project/logs.rs`, `widgets/log_view.rs`, `widgets/hint_box.rs` |
| 1.3e | Project page · Logs tab, many processes, All selected | [`screens/1.3e-project-logs-all.html`](screens/1.3e-project-logs-all.html) | 1100×640 | `crates/app/src/ui/pages/project/logs.rs`, `widgets/log_view.rs` |
| 1.3f | Project page · Behaviour, run app processes in a terminal window | [`screens/1.3f-project-behaviour.html`](screens/1.3f-project-behaviour.html) | 1100×640 | `crates/app/src/ui/pages/project/behaviour.rs` |
| 1.3g | Project page · Logs tab when the app runs in a terminal window | [`screens/1.3g-project-logs-terminal.html`](screens/1.3g-project-logs-terminal.html) | 1100×640 | `crates/app/src/ui/pages/project/logs.rs`, `widgets/empty_state.rs` |
| 1.3i | Project page · Runtime of a project whose PHP build is missing | [`screens/1.3i-project-runtime-missing-build.html`](screens/1.3i-project-runtime-missing-build.html) | 1100×640 | `crates/app/src/ui/pages/project/header.rs`, `runtime.rs`, `widgets/missing_build.rs` |
| 1.3j | Project page · Runtime with Start with and connection details to copy (MySQL and Redis) | [`screens/1.3j-project-runtime-start-with.html`](screens/1.3j-project-runtime-start-with.html) | 1100×1080 | `crates/app/src/ui/pages/project/runtime.rs`, `widgets/multi_select.rs` |
| 1.3k | Project page · settings changed elsewhere while the PHP tab has unsaved edits (the band) | [`screens/1.3k-project-changed-elsewhere.html`](screens/1.3k-project-changed-elsewhere.html) | 1100×640 | `crates/app/src/ui/pages/project/mod.rs`, `widgets/outside_changes.rs` |
| 1.3l | Project page · Logs tab, Starting until the URL answers HTTP | [`screens/1.3l-project-http-wait.html`](screens/1.3l-project-http-wait.html) | 1100×640 | `crates/app/src/ui/pages/project/logs.rs`, `header.rs` |
| 1.3m | Project page · Logs tab, a started project that gave no HTTP answer within the start timeout runs on with a warning | [`screens/1.3m-project-no-http-answer.html`](screens/1.3m-project-no-http-answer.html) | 1100×640 | `crates/app/src/ui/pages/project/logs.rs`, `header.rs` |
| 1.4 | New project · Joomla at the minimum size: the form scrolls, the footer stays | [`screens/1.4-new-project.html`](screens/1.4-new-project.html) | 1100×640 | `crates/app/src/ui/dialogs/new_project.rs` |
| 1.4b | New project · Blank with Node.js | [`screens/1.4b-new-project-blank.html`](screens/1.4b-new-project-blank.html) | 1100×640 | `crates/app/src/ui/dialogs/new_project.rs` |
| 1.4c | New project · Start with, Joomla suggests the first MySQL instance | [`screens/1.4c-new-project-start-with.html`](screens/1.4c-new-project-start-with.html) | 1100×940 | `crates/app/src/ui/dialogs/new_project.rs`, `widgets/multi_select.rs` |
| 1.4d | New project · Start with open upward (no room below), instances grouped by engine | [`screens/1.4d-new-project-start-with-open.html`](screens/1.4d-new-project-start-with-open.html) | 1100×640 | `crates/app/src/ui/dialogs/new_project.rs`, `widgets/multi_select.rs` |
| 1.4ds | New project · Start with open with a Meilisearch group, the list at its height limit and scrolling | [`screens/1.4ds-new-project-start-with-scroll.html`](screens/1.4ds-new-project-start-with-scroll.html) | 1100×640 | `crates/app/src/ui/dialogs/new_project.rs`, `widgets/multi_select.rs` |
| 1.4e | New project · Start with open, no database instances yet | [`screens/1.4e-new-project-start-with-empty.html`](screens/1.4e-new-project-start-with-empty.html) | 1100×940 | `crates/app/src/ui/dialogs/new_project.rs`, `widgets/multi_select.rs` |
| 1.4f | New project · Laravel: Node.js required, built once at creation | [`screens/1.4f-new-project-laravel.html`](screens/1.4f-new-project-laravel.html) | 1100×900 | `crates/app/src/ui/dialogs/new_project.rs` |
| 1.4g | New project · Blank with PHP: an empty folder, a terminal after creating | [`screens/1.4g-new-project-blank-php.html`](screens/1.4g-new-project-blank-php.html) | 1100×980 | `crates/app/src/ui/dialogs/new_project.rs` |
| 1.5 | On start commands | [`screens/1.5-on-start-commands.html`](screens/1.5-on-start-commands.html) | 1100×640 | `crates/app/src/ui/dialogs/on_start.rs` |
| 1.6 | Delete project | [`screens/1.6-delete-project.html`](screens/1.6-delete-project.html) | 1100×640 | `crates/app/src/ui/dialogs/delete_project.rs` |
| 1.7 | Duplicate with another version | [`screens/1.7-duplicate-project.html`](screens/1.7-duplicate-project.html) | 1100×640 | `crates/app/src/ui/dialogs/duplicate_project.rs` |
| 1.8 | Share project · on your own domain, Laravel with Vite running | [`screens/1.8-share-project.html`](screens/1.8-share-project.html) | 1100×640 | `crates/app/src/ui/dialogs/share_project.rs` |
| 1.8b | Share project · quick link, WordPress with a fixed address | [`screens/1.8b-share-project-quick.html`](screens/1.8b-share-project-quick.html) | 1100×640 | `crates/app/src/ui/dialogs/share_project.rs` |
| 2.1 | Databases | [`screens/2.1-databases.html`](screens/2.1-databases.html) | 1100×640 | `crates/app/src/ui/pages/databases.rs` |
| 2.1x | Databases · Adminer downloading | [`screens/2.1x-databases-adminer-downloading.html`](screens/2.1x-databases-adminer-downloading.html) | 1100×760 | `crates/app/src/ui/pages/databases/tables.rs` |
| 2.1p | Databases · a PostgreSQL instance | [`screens/2.1p-databases-postgresql.html`](screens/2.1p-databases-postgresql.html) | 1100×640 | `crates/app/src/ui/pages/databases/mod.rs` |
| 2.1m | Databases · a MongoDB instance, authentication off, Compass not installed, the Copy .env tooltip | [`screens/2.1m-databases-mongodb.html`](screens/2.1m-databases-mongodb.html) | 1100×640 | `crates/app/src/ui/pages/databases/mod.rs`, `tables.rs`, `connection.rs` |
| 2.1mb | Databases · MongoDB with authentication on, Open in Compass, the first Backup getting MongoDB Database Tools | [`screens/2.1mb-databases-mongodb-auth.html`](screens/2.1mb-databases-mongodb-auth.html) | 1100×700 | `crates/app/src/ui/pages/databases/mod.rs`, `tables.rs`, `connection.rs` |
| 2.1s | Databases · a Meilisearch instance, master key off, the Copy .env tooltip, the Backups card with dumps | [`screens/2.1s-databases-meilisearch.html`](screens/2.1s-databases-meilisearch.html) | 1100×820 | `crates/app/src/ui/pages/databases/mod.rs`, `tables.rs`, `connection.rs` |
| 2.1sb | Databases · Meilisearch with the master key on, Restore asking before it replaces all data | [`screens/2.1sb-databases-meilisearch-key.html`](screens/2.1sb-databases-meilisearch-key.html) | 1100×1000 | `crates/app/src/ui/pages/databases/mod.rs`, `tables.rs`, `connection.rs` |
| 2.1g | Databases · ten instances in six groups, the engine filter, MONGODB folded, the tooltip of a line | [`screens/2.1g-databases-many.html`](screens/2.1g-databases-many.html) | 1100×640 | `crates/app/src/ui/pages/databases/mod.rs` |
| 2.1gf | Databases · the engine filter set to MySQL | [`screens/2.1gf-databases-filtered.html`](screens/2.1gf-databases-filtered.html) | 1100×640 | `crates/app/src/ui/pages/databases/mod.rs` |
| 2.1t | Databases · a long start: Starting · 2:31, the server's last log line, Stop works | [`screens/2.1t-databases-slow-start.html`](screens/2.1t-databases-slow-start.html) | 1100×640 | `crates/app/src/ui/pages/databases/mod.rs` |
| 2.2 | Add database instance | [`screens/2.2-add-instance.html`](screens/2.2-add-instance.html) | 1100×640 | `crates/app/src/ui/dialogs/add_instance.rs` |
| 2.2m | Add database instance · MongoDB, mongosh comes with the first instance | [`screens/2.2m-add-instance-mongodb.html`](screens/2.2m-add-instance-mongodb.html) | 1100×640 | `crates/app/src/ui/dialogs/add_instance.rs` |
| 2.2s | Add database instance · Meilisearch, the Version list open with end of life lines | [`screens/2.2s-add-instance-meilisearch.html`](screens/2.2s-add-instance-meilisearch.html) | 1100×640 | `crates/app/src/ui/dialogs/add_instance.rs` |
| 2.3 | Create database | [`screens/2.3-create-database.html`](screens/2.3-create-database.html) | 1100×640 | `crates/app/src/ui/dialogs/create_database.rs` |
| 2.4 | Create user | [`screens/2.4-create-user.html`](screens/2.4-create-user.html) | 1100×640 | `crates/app/src/ui/dialogs/create_user.rs` |
| 2.5 | Edit access | [`screens/2.5-edit-access.html`](screens/2.5-edit-access.html) | 1100×640 | `crates/app/src/ui/dialogs/edit_access.rs` |
| 2.6 | Reset password | [`screens/2.6-reset-password.html`](screens/2.6-reset-password.html) | 1100×640 | `crates/app/src/ui/dialogs/reset_password.rs` |
| 2.7 | Import into a database (no instance dropdown since design updates AJ) | [`screens/2.7-import-database.html`](screens/2.7-import-database.html) | 1100×640 | `crates/app/src/ui/dialogs/import_database.rs` |
| 2.8 | Instance config (MySQL, running: the build cannot change), with Remove instance… | [`screens/2.8-instance-config.html`](screens/2.8-instance-config.html) | 1100×640 | `crates/app/src/ui/dialogs/instance_config.rs` |
| 2.8b | Instance config · Redis, stopped, with a password | [`screens/2.8b-instance-config-redis.html`](screens/2.8b-instance-config-redis.html) | 1100×640 | `crates/app/src/ui/dialogs/instance_config.rs` |
| 2.8c | Instance config · PostgreSQL | [`screens/2.8c-instance-config-postgresql.html`](screens/2.8c-instance-config-postgresql.html) | 1100×640 | `crates/app/src/ui/dialogs/instance_config.rs` |
| 2.8d | Instance config · options changed elsewhere while the dialog has an unsaved edit (the band) | [`screens/2.8d-instance-config-changed-elsewhere.html`](screens/2.8d-instance-config-changed-elsewhere.html) | 1100×760 | `crates/app/src/ui/dialogs/instance_config.rs`, `widgets/outside_changes.rs` |
| 2.8m | Instance config · MongoDB, Authentication being turned on | [`screens/2.8m-instance-config-mongodb.html`](screens/2.8m-instance-config-mongodb.html) | 1100×640 | `crates/app/src/ui/dialogs/instance_config.rs` |
| 2.8s | Instance config · Meilisearch, the master key being turned on | [`screens/2.8s-instance-config-meilisearch.html`](screens/2.8s-instance-config-meilisearch.html) | 1100×640 | `crates/app/src/ui/dialogs/instance_config.rs` |
| 2.9 | Remove instance · projects that start with it, the data folder deleted, backups kept | [`screens/2.9-remove-instance.html`](screens/2.9-remove-instance.html) | 1100×640 | `crates/app/src/ui/dialogs/remove_instance.rs` |
| 3.1 | Services | [`screens/3.1-services.html`](screens/3.1-services.html) | 1100×640 | `crates/app/src/ui/pages/services.rs` |
| 3.1b | Services · the Mailpit Build list open | [`screens/3.1b-services-mailpit-build.html`](screens/3.1b-services-mailpit-build.html) | 1100×640 | `crates/app/src/ui/pages/services.rs` |
| 3.2 | Components · installed builds, folder names, scan results | [`screens/3.2-components.html`](screens/3.2-components.html) | 1100×640 | `crates/app/src/ui/pages/components.rs` |
| 3.2c | Components · checking for new versions | [`screens/3.2c-components-checking.html`](screens/3.2c-components-checking.html) | 1100×640 | `crates/app/src/ui/pages/components.rs` |
| 3.2d | Components · check finished, a source failed | [`screens/3.2d-components-check-failed.html`](screens/3.2d-components-check-failed.html) | 1100×640 | `crates/app/src/ui/pages/components.rs` |
| 3.3 | Install component · nothing picked yet, archived builds and search | [`screens/3.3-install-component.html`](screens/3.3-install-component.html) | 1100×640 | `crates/app/src/ui/dialogs/install_component.rs` |
| 3.3b | Install component · old build warning (PHP 5.6) | [`screens/3.3b-install-component-old-build.html`](screens/3.3b-install-component-old-build.html) | 1100×640 | `crates/app/src/ui/dialogs/install_component.rs`, `widgets/hint_box.rs` |
| 3.3c | Install component · installing, with Cancel | [`screens/3.3c-install-component-installing.html`](screens/3.3c-install-component-installing.html) | 1100×640 | `crates/app/src/ui/dialogs/install_component.rs` |
| 3.3d | Install component · Node.js with every major, end-of-life majors below (Bun, Composer and MariaDB follow it, design updates AD) | [`screens/3.3d-install-component-node-older.html`](screens/3.3d-install-component-node-older.html) | 1100×640 | `crates/app/src/ui/dialogs/install_component.rs` |
| 3.4 | Service log dialog (Web proxy) | [`screens/3.4-service-log.html`](screens/3.4-service-log.html) | 1100×640 | `crates/app/src/ui/dialogs/service_log.rs` |
| 4.1 | Settings · General tab | [`screens/4.1-settings.html`](screens/4.1-settings.html) | 1100×640 | `crates/app/src/ui/pages/settings.rs` |
| 4.1b | Settings · New projects tab, with an unsaved edit (dot) | [`screens/4.1b-settings-new-projects.html`](screens/4.1b-settings-new-projects.html) | 1100×640 | `crates/app/src/ui/pages/settings.rs` |
| 4.1c | Settings · Web and domains tab | [`screens/4.1c-settings-web-and-domains.html`](screens/4.1c-settings-web-and-domains.html) | 1100×640 | `crates/app/src/ui/pages/settings.rs` |
| 4.1d | Settings · Ports and network tab, with a field typed wrong in Web and domains (red dot) | [`screens/4.1d-settings-ports-and-network.html`](screens/4.1d-settings-ports-and-network.html) | 1100×640 | `crates/app/src/ui/pages/settings.rs` |
| 4.1e | Settings · settings changed elsewhere while New projects has an unsaved edit (the band) | [`screens/4.1e-settings-changed-elsewhere.html`](screens/4.1e-settings-changed-elsewhere.html) | 1100×640 | `crates/app/src/ui/pages/settings.rs`, `widgets/outside_changes.rs` |
| 4.1f | Settings · General, Updates with a newer PenDevo, its notes, Update and restart and Skip this version | [`screens/4.1f-settings-update-available.html`](screens/4.1f-settings-update-available.html) | 1100×1000 | `crates/app/src/ui/pages/settings.rs`, `widgets/release_notes.rs`, `sidebar.rs` |
| 4.1g | Settings · General, Check for updates running | [`screens/4.1g-settings-checking-updates.html`](screens/4.1g-settings-checking-updates.html) | 1100×780 | `crates/app/src/ui/pages/settings.rs` |
| 4.1h | Settings · General, PenDevo is the newest version | [`screens/4.1h-settings-up-to-date.html`](screens/4.1h-settings-up-to-date.html) | 1100×780 | `crates/app/src/ui/pages/settings.rs` |
| 4.1i | Settings · General, Check for updates failed (offline) | [`screens/4.1i-settings-update-check-failed.html`](screens/4.1i-settings-update-check-failed.html) | 1100×780 | `crates/app/src/ui/pages/settings.rs` |
| 4.1j | Settings · Web and domains, Local HTTPS on with the CA's last day and Renew | [`screens/4.1j-settings-https-valid-until.html`](screens/4.1j-settings-https-valid-until.html) | 1100×640 | `crates/app/src/ui/pages/settings/web.rs` |
| 4.1k | Settings · Web and domains, the CA ends in under 90 days (warning) | [`screens/4.1k-settings-https-ends-soon.html`](screens/4.1k-settings-https-ends-soon.html) | 1100×640 | `crates/app/src/ui/pages/settings/web.rs` |
| 4.2 | Update to PenDevo 0.3.0 · what is stopped and started again | [`screens/4.2-update-confirm.html`](screens/4.2-update-confirm.html) | 1100×640 | `crates/app/src/ui/dialogs/update.rs` |
| 4.2b | Updating to PenDevo 0.3.0 · downloading | [`screens/4.2b-update-downloading.html`](screens/4.2b-update-downloading.html) | 1100×640 | `crates/app/src/ui/dialogs/update.rs` |
| 4.2c | PenDevo 0.3.0 was not installed · the download does not match the manifest | [`screens/4.2c-update-hash-mismatch.html`](screens/4.2c-update-hash-mismatch.html) | 1100×640 | `crates/app/src/ui/dialogs/update.rs` |
| 4.2d | PenDevo 0.3.0 was not installed · the download failed | [`screens/4.2d-update-download-failed.html`](screens/4.2d-update-download-failed.html) | 1100×640 | `crates/app/src/ui/dialogs/update.rs` |
| 4.2e | The update did not start · PenDevo went back to 0.2.0 | [`screens/4.2e-update-rolled-back.html`](screens/4.2e-update-rolled-back.html) | 1100×640 | `crates/app/src/ui/dialogs/update.rs` |
| 4.3 | Renew the PenDevo CA · Windows asks twice | [`screens/4.3-renew-https-confirm.html`](screens/4.3-renew-https-confirm.html) | 1100×640 | `crates/app/src/ui/dialogs/renew_https.rs` |
| 5.1 | Terminal PATH · the PenDevo command off, XAMPP's PHP wins on the system PATH | [`screens/5.1-terminal-path.html`](screens/5.1-terminal-path.html) | 1100×640 | `crates/app/src/ui/pages/terminal_path.rs` |
| 5.1h | Terminal PATH · the PenDevo command on, with Copy AI rules (design updates AQ, AV) | [`screens/5.1h-terminal-path-command.html`](screens/5.1h-terminal-path-command.html) | 1100×640 | `crates/app/src/ui/pages/terminal_path.rs` |

Every screen also uses `ui/sidebar.rs`, `ui/theme.rs` and `ui/pen.rs`; the Projects screens use `widgets/services_strip.rs`.


Screens 0.1, 0.1b, 0.1c, 1.1h, 1.1i, 1.1l, 1.2, 1.2b, 1.7, 1.3c, 1.3i, 1.4, 1.8, 1.8b, 2.1p, 2.1x, 2.2, 2.8, 2.8b, 2.8c, 3.2, 3.2c, 3.2d, 3.3, 3.3b, 3.3c, 3.3d, 4.1, 4.1b, 4.1c, 4.1d, 5.1, 5.1h, the milestone 30 screens 1.1m, 1.3j, 1.4, 1.4b, 1.4c, 1.4d, 1.4e, 2.8, 2.8b, 2.8c and 2.9, the milestone 29 screens 1.1n, 1.4, 1.4c, 1.4d, 1.4e, 1.4f and 1.4g, the milestone 17 (MongoDB) screens 2.1m, 2.1mb, 2.2, 2.2m, 2.8m and 4.1d, the milestone 18 (Meilisearch) screens 2.1s, 2.1sb, 2.2, 2.2m, 2.2s, 2.8s and 4.1d, and the milestone 32 screens 2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s, 2.1sb, 2.1g, 2.1gf, 3.1, 3.1b, 3.4 and 1.4ds changed after the spec, or are not in it was last updated: read `docs/design-updates.md` for them. Add from folder (old 3.5) was removed. The Settings preview variants `https`, `dns`, `suffix` and `sharing` (no design file) open the Web and domains tab (4.1c), and `orphans` opens General (4.1); see section V.

The preview variants `2.1bk` (the Backups card), `2.1bkf` (the Backups card filtered to one database, with the backup toast) `2.7b` (Import opened by Restore) and `2.7c`/`2.7d` (Import asking before it drops the tables, with and without a backup first) have no design file; see design updates AJ and AM. They are drawn by `crates/app/src/ui/pages/databases/tables.rs` and `crates/app/src/ui/dialogs/import_database.rs`.

The milestone 22 screens 1.1o, 1.3k, 1.3l, 1.3m, 2.8d and 4.1e are not in the spec: read `docs/design-updates.md` section AU for them. Copy AI rules on 5.1h is in section AV.

The milestone 27 screens 1.1p, 4.1 (the Updates group), 4.1f to 4.1i and 4.2 to 4.2e are not in the spec: read `docs/design-updates.md` section AW for them. They wait for the owner's approval.

The milestone 36 screens 4.1j, 4.1k and 4.3 (renewing the Local HTTPS CA) are not in the spec: read `docs/design-updates.md` section AX for them. Screen 1.1r (the QR code of a share link, roadmap 36.14) is in section O, item 8, and screen 1.1s (a share whose link does not reach the project yet, roadmap 36.15) in item 9.

The milestone 36 screen 2.1t (a database start that takes long) is not in the spec: read `docs/design-updates.md` section AZ for it; the preview `strip-starting` shows the time spent on the Services strip.

The preview variant `5.1n` (the PenDevo command row without `pendevo-cli.exe`) has no design file; see design updates AQ.3.

The preview variant `1.3js` (the project page with a linked Meilisearch instance, its master key on) has no design file; it is 1.3j with design updates AO.10, drawn by the same files. `1.4ds` (Start with open with a Meilisearch group) got a design file in milestone 32 for the list's height limit (design updates AP.6).
