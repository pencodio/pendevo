//! Fixtures of the Databases screens (2.x) and of the instances other screens link to.

use std::path::{Path, PathBuf};

use pendevo_core::api::{
    BackupInfo, BackupReason, IndexInfo, InstanceStatus, InstanceView, Notice, NoticeAction,
    NoticeLevel, ProcessState, SearchKeyState, Snapshot, Task, TaskKind, TaskState,
};
use pendevo_core::catalog::ComponentKind;
use pendevo_core::databases::admin::Access;
use pendevo_core::databases::instance::{DbUser, Engine};
use pendevo_core::databases::secret::Secret;
use pendevo_core::ports::Port;

use super::builders::{
    build_id, database, download_folder_name, id, installed_build, instance, instance_view,
    release, simple_builds,
};

/// Returns the instances every screen starts with: MySQL 8.4 running, MySQL 8.0 and Redis
/// stopped.
///
/// * `now` - the fixtures' clock.
///
/// Returns the instances.
pub(super) fn instances(now: u64) -> Vec<InstanceView> {
    vec![
        instance_view(
            instance("mysql-8.4", Engine::Mysql, "8.4.7", 3307),
            ProcessState::Running,
            Some(now - 3_600_000),
        ),
        instance_view(
            instance("mysql-8.0", Engine::Mysql, "8.0.44", 3308),
            ProcessState::Stopped,
            None,
        ),
        instance_view(
            instance("redis", Engine::Redis, "8.10.0", 6379),
            ProcessState::Stopped,
            None,
        ),
    ]
}

/// The Databases screens: MySQL 8.4 running with joomla_demo, shop and old_test (crm too in
/// 2.5) and the user shop; MySQL 8.0 and Redis stopped; an import running in 2.7.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn databases(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let installed = [
        (ComponentKind::Mysql, "8.4.11"),
        (ComponentKind::Mysql, "8.0.46"),
        (ComponentKind::Redis, "8.10.0"),
        (ComponentKind::Adminer, "5.4.1"),
    ];
    snapshot.components.installed = simple_builds(&installed);
    add_engine_instances(snapshot, screen, now);
    let backups = snapshot.folders.data.join("backups").join("mysql-8.4");
    for view in &mut snapshot.instances {
        match view.instance.name.as_str() {
            "mysql-8.4" => mysql_84(view, screen, now, &backups),
            "mysql-8.0" => view.instance.version = "8.0.46".to_owned(),
            "redis" => redis(view, screen),
            _ => {}
        }
    }
    adminer_screens(snapshot, screen);
    connection_strip_screens(snapshot, screen, now);
    add_pending_rows(snapshot, screen, now);
    name_instances(snapshot, screen);
    if screen == "2.1t" {
        slow_start(snapshot, now);
    }
    if screen == "2.1n" {
        // Not a design screen: no instance yet, the empty state.
        snapshot.instances.clear();
    }
    if screen == "2.1bkf" {
        backup_made_toast(snapshot, now);
    }
    if screen == "2.7rp" {
        // shop-api runs and starts with mysql-8.4: Import warns about it as the command
        // does (roadmap 42.7).
        for view in &mut snapshot.projects {
            if view.name() == "shop-api" {
                view.status = pendevo_core::api::ProjectStatus::Running;
                view.project.start_with = vec!["mysql-8.4".to_owned()];
            }
        }
    }
    if screen == "2.7" {
        snapshot.tasks.push(Task {
            id: 7,
            kind: TaskKind::Import {
                instance: "mysql-8.4".to_owned(),
                database: "shop".to_owned(),
                file: "shop-live-2026-11-28.sql.gz".to_owned(),
                collation_changes: vec!["utf8mb4_uca1400_ai_ci → utf8mb4_0900_ai_ci".to_owned()],
            },
            step: "Backup done · now importing".to_owned(),
            done_bytes: 182_000_000,
            total_bytes: Some(412_000_000),
            state: TaskState::Running,
        });
    }
}

/// A long start (2.1t, design updates AZ): MySQL 8.4 recovers after a crash and has been
/// starting for 2:31; its row shows the time and the last line of its log.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn slow_start(snapshot: &mut Snapshot, now: u64) {
    let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.name == "mysql-8.4")
    else {
        return;
    };
    view.state = ProcessState::Starting;
    view.busy = Some("Starting".to_owned());
    view.status = InstanceStatus::Starting;
    view.started_ms = Some(now - 151_000);
    view.databases.clear();
    view.start_line = Some(
        "2026-12-06T16:53:02.118405Z 1 [Note] [MY-013083] [InnoDB] Applying a batch of 18452 redo log records ... 70%"
            .to_owned(),
    );
}

/// Adds the instances and builds of the screens about other engines (PostgreSQL, MongoDB,
/// Meilisearch, many instances), and takes out MySQL 8.0 where the design adds it.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn add_engine_instances(snapshot: &mut Snapshot, screen: &str, now: u64) {
    if screen == "2.1p" || screen == "2.8c" {
        add_postgresql(snapshot, now);
    }
    if matches!(screen, "2.4p" | "2.4pa" | "2.5p") {
        add_postgresql_users(snapshot, screen, now);
    }
    if matches!(screen, "2.1m" | "2.1mb" | "2.8m") {
        add_mongodb(snapshot, screen, now);
    }
    if matches!(screen, "2.1s" | "2.1sb" | "2.2s" | "2.8s") {
        add_meilisearch(snapshot, screen, now);
    }
    if matches!(screen, "2.1g" | "2.1gf" | "2.1ig") {
        add_many_instances(snapshot, now);
    }
    if screen == "2.2m" {
        // MongoDB 8.0 is installed, MongoDB Shell not yet: the first instance brings it.
        let mut installed = simple_builds(&[(ComponentKind::Mongodb, "8.0.38")]);
        snapshot.components.installed.append(&mut installed);
    }
    if screen == "2.2" {
        // The design adds the MySQL 8.0 instance, so it does not exist yet.
        snapshot
            .instances
            .retain(|view| view.instance.name != "mysql-8.0");
    }
}

/// Fills in MySQL 8.4 of the Databases screens: its databases, the user shop, its backups,
/// the projects linked to it (2.9) and its config (2.8, 2.8d).
///
/// * `view` - the mysql-8.4 instance.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
/// * `backups` - its backups folder.
fn mysql_84(view: &mut InstanceView, screen: &str, now: u64, backups: &Path) {
    let day = 86_400_000;
    view.instance.version = "8.4.11".to_owned();
    view.instance.start_on_open = true;
    view.disk_bytes = Some(88_000_000);
    let mut databases = vec![
        database("joomla_demo", 24, None),
        database("shop", 61, Some(now - day)),
        database("old_test", 3, Some(now - 2 * day)),
    ];
    if screen == "2.5" {
        databases.insert(2, database("crm", 2, None));
    }
    view.databases = databases;
    // 2.7e lists the users that can import into shop; 2.7f has none (design updates BE).
    let users: &[&str] = match screen {
        "2.4" | "2.7f" => &[],
        "2.7e" => &["shop_user", "shop_reader"],
        _ => &["shop"],
    };
    for name in users {
        let access = if screen == "2.5" {
            Access::Databases(vec!["shop".to_owned(), "old_test".to_owned()])
        } else {
            Access::Databases(vec!["shop".to_owned()])
        };
        if let Ok(password) = Secret::protect("fixture-password") {
            view.instance.users.push(DbUser {
                name: (*name).to_owned(),
                password,
                access,
            });
        }
    }
    view.backups = if matches!(screen, "2.1bk" | "2.1bkf") {
        backups_card_list(backups, now)
    } else {
        recent_shop_backups(backups, now)
    };
    if screen == "2.9" {
        view.linked_by = vec![id("shop-api"), id("blog-wp")];
    }
    if screen == "2.8" || screen == "2.8d" {
        view.instance.config.innodb_buffer_pool_size = "512M".to_owned();
        view.instance.config.max_connections = 300;
    }
    if screen == "2.8d" {
        // Changed elsewhere while Instance config was open (see set_up_databases).
        view.instance.config.innodb_buffer_pool_size = "1G".to_owned();
        view.instance.config.max_allowed_packet = "256M".to_owned();
    }
}

/// Returns the five daily backups of shop most Databases screens show. The newest one has its
/// reason in its name; older ones were made before PenDevo recorded it.
///
/// * `folder` - the instance's backups folder.
/// * `now` - the fixtures' clock.
///
/// Returns the backups, newest first.
fn recent_shop_backups(folder: &Path, now: u64) -> Vec<BackupInfo> {
    let day = 86_400_000;
    (0..5)
        .map(|index| {
            let (tag, reason) = if index == 0 {
                ("-manual", Some(BackupReason::Manual))
            } else {
                ("", None)
            };
            BackupInfo {
                database: "shop".to_owned(),
                path: folder.join(format!("shop-2026-11-{}-1012{tag}.sql.gz", 29 - index)),
                size_bytes: 61_000_000,
                made_ms: now - (index + 1) * day,
                reason,
            }
        })
        .collect()
}

/// Fills in Redis of the Databases screens: port 6380, and its config in 2.8b.
///
/// * `view` - the redis instance.
/// * `screen` - the screen number.
fn redis(view: &mut InstanceView, screen: &str) {
    view.instance.port = Port(6380);
    if screen == "2.8b" {
        view.instance.config.maxmemory = "256M".to_owned();
        view.instance.config.maxmemory_policy = "allkeys-lru".to_owned();
        view.instance.config.password = Secret::protect("kq8-Vt2r-Xw9p-4mZ").ok();
    }
}

/// The Adminer screens with no design file: the Adminer button before Adminer is installed
/// (2.1y), and the strip while the first Adminer click downloads it (2.1x, 2.1cb).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number; other screens get nothing.
fn adminer_screens(snapshot: &mut Snapshot, screen: &str) {
    if !matches!(screen, "2.1y" | "2.1x" | "2.1cb") {
        return;
    }
    snapshot
        .components
        .installed
        .retain(|build| build.kind != ComponentKind::Adminer);
    if screen == "2.1x" || screen == "2.1cb" {
        snapshot.tasks.push(Task {
            id: 8,
            kind: TaskKind::Install {
                kind: ComponentKind::Adminer,
                version: "5.4.1".to_owned(),
                arch: pendevo_core::builds::Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 300_000,
            total_bytes: Some(500_000),
            state: TaskState::Running,
        });
    }
}

/// The toast of the backup just made, with Show in folder (2.1bkf).
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn backup_made_toast(snapshot: &mut Snapshot, now: u64) {
    let file = "shop-2026-11-29-1012-manual.sql.gz";
    snapshot.notices.push(Notice {
        id: 20,
        level: NoticeLevel::Success,
        text: format!("Backed up shop to {file}."),
        at_ms: now,
        action: Some(NoticeAction::ShowInFolder(
            snapshot
                .folders
                .data
                .join("backups")
                .join("mysql-8.4")
                .join(file),
        )),
    });
}

/// Adds the rows of design updates AL: in 2.1p crm is being created and old_logs dropped
/// (its backup runs), in 2.1bk shop is being backed up, and in 2.1m analytics is being
/// backed up while its row asks "Cancel this backup?".
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn add_pending_rows(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let backup = |id: u64, instance: &str, database: &str| Task {
        id,
        kind: TaskKind::Backup {
            instance: instance.to_owned(),
            database: database.to_owned(),
        },
        step: "Dumping".to_owned(),
        done_bytes: 0,
        total_bytes: None,
        state: TaskState::Running,
    };
    match screen {
        "2.1p" => {
            if let Some(view) = snapshot
                .instances
                .iter_mut()
                .find(|view| view.instance.name == "postgresql-18")
            {
                view.creating.push("crm".to_owned());
                view.databases
                    .push(database("old_logs", 8, Some(now - 5 * 86_400_000)));
                view.dropping.push("old_logs".to_owned());
            }
            // A drop runs as its own task, without a backup (roadmap 42.6a).
            snapshot.tasks.push(Task {
                id: 11,
                kind: TaskKind::DropDatabase {
                    instance: "postgresql-18".to_owned(),
                    database: "old_logs".to_owned(),
                },
                step: pendevo_core::api::DROPPING_STEP.to_owned(),
                done_bytes: 0,
                total_bytes: None,
                state: TaskState::Running,
            });
        }
        "2.1bk" => snapshot.tasks.push(backup(12, "mysql-8.4", "shop")),
        "2.1m" => snapshot.tasks.push(backup(13, "mongodb-8.0", "analytics")),
        _ => {}
    }
}

/// Returns the backups of mysql-8.4 in the Backups card screens (2.1bk, 2.1bkf): twelve
/// backups, newest first, of shop and old_test, and of crm_old and blog_test, which were
/// dropped; the older ones were made before PenDevo recorded the reason.
///
/// * `folder` - the instance's backups folder.
/// * `now` - the fixtures' clock.
pub(super) fn backups_card_list(folder: &std::path::Path, now: u64) -> Vec<BackupInfo> {
    let hour = 3_600_000;
    let day = 24 * hour;
    let rows: [(&str, u64, Option<BackupReason>, u64, &str); 12] = [
        (
            "shop",
            day,
            Some(BackupReason::Manual),
            61,
            "2026-11-29-1012-manual",
        ),
        (
            "shop",
            2 * day,
            Some(BackupReason::BeforeImport),
            60,
            "2026-11-28-1640-before-import",
        ),
        (
            "old_test",
            2 * day + 3 * hour,
            Some(BackupReason::Manual),
            3,
            "2026-11-28-1312-manual",
        ),
        (
            "crm_old",
            3 * day,
            Some(BackupReason::BeforeDrop),
            9,
            "2026-11-27-1012-before-drop",
        ),
        ("shop", 4 * day, None, 59, "2026-11-26-1012"),
        ("shop", 5 * day, None, 59, "2026-11-25-1012"),
        ("shop", 6 * day, None, 58, "2026-11-24-1012"),
        (
            "blog_test",
            7 * day,
            Some(BackupReason::BeforeDrop),
            14,
            "2026-11-23-1012-before-drop",
        ),
        ("shop", 8 * day, None, 57, "2026-11-22-1012"),
        (
            "old_test",
            9 * day,
            Some(BackupReason::BeforeImport),
            3,
            "2026-11-21-1012-before-import",
        ),
        ("shop", 10 * day, None, 57, "2026-11-20-1012"),
        ("shop", 12 * day, None, 56, "2026-11-18-1012"),
    ];
    rows.into_iter()
        .map(|(database, ago, reason, megabytes, stamp)| BackupInfo {
            database: database.to_owned(),
            path: folder.join(format!("{database}-{stamp}.sql.gz")),
            size_bytes: megabytes * 1_000_000,
            made_ms: now - ago,
            reason,
        })
        .collect()
}

/// Adds the running PostgreSQL 18 instance of 2.1p and 2.8c, with the database shop and its
/// user.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn add_postgresql(snapshot: &mut Snapshot, now: u64) {
    let day = 86_400_000;
    let mut installed = simple_builds(&[(ComponentKind::Postgresql, "18.7")]);
    snapshot.components.installed.append(&mut installed);
    let mut instance = instance("postgresql-18", Engine::Postgresql, "18.7", 5433);
    instance.config.shared_buffers = "256MB".to_owned();
    instance.config.work_mem = "16MB".to_owned();
    instance.config.log_min_duration_statement = 500;
    if let Ok(password) = Secret::protect("fixture-password") {
        instance.users.push(DbUser {
            name: "shop".to_owned(),
            password,
            access: Access::Databases(vec!["shop".to_owned()]),
        });
    }
    let mut view = instance_view(instance, ProcessState::Running, Some(now - 3_600_000));
    view.disk_bytes = Some(47_000_000);
    view.databases = vec![
        database("shop", 12, Some(now - day)),
        database("analytics", 31, None),
    ];
    snapshot.instances.push(view);
}

/// Adds the PostgreSQL 18 instance of Create user (2.4p, 2.4pa) and Edit access (2.5p), on
/// port 5432 with the databases of those designs. In 2.4p and 2.4pa it has no user yet; in
/// 2.5p shop can use shop and old_test.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
fn add_postgresql_users(snapshot: &mut Snapshot, screen: &str, now: u64) {
    add_postgresql(snapshot, now);
    let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.name == "postgresql-18")
    else {
        return;
    };
    view.instance.port = Port(5432);
    if screen == "2.5p" {
        view.databases = vec![
            database("reports", 9, None),
            database("shop", 61, None),
            database("analytics", 18, None),
            database("old_test", 3, None),
        ];
        for user in &mut view.instance.users {
            user.access = Access::Databases(vec!["shop".to_owned(), "old_test".to_owned()]);
        }
    } else {
        view.databases = vec![database("analytics", 18, None), database("shop", 61, None)];
        view.instance.users.clear();
    }
}

/// Adds the MongoDB screens' instances (2.1m, 2.1mb, 2.8m): MongoDB 8.0 running with shop
/// and analytics, PostgreSQL 18 stopped, and no MySQL 8.0. In 2.1mb authentication is on with
/// the user shop, Compass is installed and the first Backup of shop gets MongoDB Database
/// Tools; in 2.8m the Authentication switch is being turned on.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn add_mongodb(snapshot: &mut Snapshot, screen: &str, now: u64) {
    let day = 86_400_000;
    snapshot
        .instances
        .retain(|view| view.instance.name != "mysql-8.0");
    add_postgresql(snapshot, now);
    if let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.name == "postgresql-18")
    {
        view.state = ProcessState::Stopped;
        view.status = InstanceStatus::from_parts(None, &view.state);
        view.started_ms = None;
        view.databases.clear();
        view.disk_bytes = None;
    }
    let mut installed = simple_builds(&[
        (ComponentKind::Mongodb, "8.0.38"),
        (ComponentKind::Mongosh, "2.14.3"),
    ]);
    snapshot.components.installed.append(&mut installed);
    let mut instance = instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018);
    if screen == "2.1mb" {
        instance.config.auth = true;
        instance.admin_password = Secret::protect("fixture-admin-password").ok();
        if let Ok(password) = Secret::protect("fixture-password") {
            instance.users.push(DbUser {
                name: "shop".to_owned(),
                password,
                access: Access::Databases(vec!["shop".to_owned()]),
            });
        }
        snapshot.compass = Some(PathBuf::from(
            r"C:\Users\you\AppData\Local\MongoDBCompass\MongoDBCompass.exe",
        ));
        snapshot.tasks.push(Task {
            id: 9,
            kind: TaskKind::Backup {
                instance: "mongodb-8.0".to_owned(),
                database: "shop".to_owned(),
            },
            step: pendevo_core::api::GETTING_DATABASE_TOOLS_STEP.to_owned(),
            done_bytes: 12_000_000,
            total_bytes: Some(46_000_000),
            state: TaskState::Running,
        });
    }
    let mut view = instance_view(instance, ProcessState::Running, Some(now - 3_600_000));
    view.disk_bytes = Some(164_000_000);
    view.databases = vec![
        database("shop", 18, Some(now - day)),
        database("analytics", 140, None),
    ];
    snapshot.instances.push(view);
}

/// Adds the instances of the many-instances screens (2.1g, 2.1gf): ten instances in six
/// groups, MySQL 5.7 running with five databases, MariaDB 11.8 crashed, PostgreSQL 17
/// stopped, Redis 8.10 running, a second Redis stopped and Meilisearch running, with the
/// MONGODB group folded (design updates AP).
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn add_many_instances(snapshot: &mut Snapshot, now: u64) {
    let started = Some(now - 3_600_000);
    add_postgresql(snapshot, now);
    let mut installed = simple_builds(&[
        (ComponentKind::Mysql, "5.7.44"),
        (ComponentKind::Mariadb, "11.8.10"),
        (ComponentKind::Postgresql, "17.6"),
        (ComponentKind::Mongodb, "8.0.38"),
        (ComponentKind::Redis, "7.4.7"),
        (ComponentKind::Meilisearch, "1.59.0"),
    ]);
    snapshot.components.installed.append(&mut installed);
    if let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.name == "redis")
    {
        view.state = ProcessState::Running;
        view.status = InstanceStatus::from_parts(None, &view.state);
        view.started_ms = started;
    }
    let mut mysql = instance_view(
        instance("mysql-5.7", Engine::Mysql, "5.7.44", 3310),
        ProcessState::Running,
        started,
    );
    mysql.databases = ["legacy", "forum", "wiki", "crm_old", "stats"]
        .into_iter()
        .map(|name| database(name, 4, None))
        .collect();
    let crashed = ProcessState::Crashed {
        reason: "exited with code 1".to_owned(),
        exit_code: Some(1),
        will_restart: false,
    };
    let mariadb = instance_view(
        instance("mariadb-11.8", Engine::Mariadb, "11.8.10", 3309),
        crashed,
        None,
    );
    let postgresql = instance_view(
        instance("postgresql-17", Engine::Postgresql, "17.6", 5434),
        ProcessState::Stopped,
        None,
    );
    let mut mongodb = instance_view(
        instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018),
        ProcessState::Running,
        started,
    );
    mongodb.databases = vec![database("shop", 18, None)];
    let redis = instance_view(
        instance("redis-7.4", Engine::Redis, "7.4.7", 6381),
        ProcessState::Stopped,
        None,
    );
    let mut search = instance_view(
        instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701),
        ProcessState::Running,
        started,
    );
    search.indexes = ["posts", "users", "products"]
        .into_iter()
        .map(|name| IndexInfo {
            name: name.to_owned(),
            documents: 100,
        })
        .collect();
    snapshot
        .instances
        .extend([mysql, mariadb, postgresql, mongodb, redis, search]);
    snapshot.settings.databases_folded = vec![Engine::Mongodb];
}

/// Adds the Meilisearch screens' instances (2.1s, 2.1sb, 2.2s, 2.8s): Meilisearch 1.59 running
/// with three indexes and three dumps, MongoDB 8.0 stopped, and no MySQL 8.0. In 2.1sb the
/// master key is on; 2.2s has the newest build of the three newest lines installed, the two
/// older lines past their end of life.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn add_meilisearch(snapshot: &mut Snapshot, screen: &str, now: u64) {
    snapshot
        .instances
        .retain(|view| view.instance.name != "mysql-8.0");
    let versions: &[&str] = if screen == "2.2s" {
        &["1.59.0", "1.58.3", "1.57.2"]
    } else {
        &["1.59.0"]
    };
    for version in versions {
        let mut installed = simple_builds(&[(ComponentKind::Meilisearch, version)]);
        snapshot.components.installed.append(&mut installed);
        let mut entry = release(ComponentKind::Meilisearch, version, "x64", 353, false);
        entry.end_of_life_mark = *version != "1.59.0";
        snapshot.components.catalog.push(entry);
    }
    if screen == "2.2s" {
        // The design adds the first Meilisearch instance.
        return;
    }
    let mongodb = instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018);
    let mut installed = simple_builds(&[(ComponentKind::Mongodb, "8.0.38")]);
    snapshot.components.installed.append(&mut installed);
    snapshot
        .instances
        .push(instance_view(mongodb, ProcessState::Stopped, None));
    snapshot
        .instances
        .push(meilisearch_view(screen == "2.1sb", now));
}

/// Returns Meilisearch 1.59 running with three indexes and three dumps.
///
/// * `master_key` - whether its master key is on.
/// * `now` - the fixtures' clock.
fn meilisearch_view(master_key: bool, now: u64) -> InstanceView {
    let minute = 60_000;
    let hour = 60 * minute;
    let day = 24 * hour;
    let mut search = instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701);
    search.config.master_key = master_key;
    if master_key {
        search.config.master_key_secret = Secret::protect("fixture-master-key-0123").ok();
    }
    let mut view = instance_view(search, ProcessState::Running, Some(now - 3_600_000));
    view.disk_bytes = Some(42_000_000);
    view.indexes = [("posts", 10_214), ("users", 2_140), ("products", 126)]
        .into_iter()
        .map(|(name, documents)| IndexInfo {
            name: name.to_owned(),
            documents,
        })
        .collect();
    let folder = view.backups_folder.clone();
    // The fixtures' clock reads Nov 30, 12:00.
    let dumps = [
        (
            day + hour + 48 * minute,
            BackupReason::Manual,
            6_100_000,
            "2026-11-29-1012-manual",
        ),
        (
            day + 17 * hour + 20 * minute,
            BackupReason::BeforeRestore,
            6_000_000,
            "2026-11-28-1840-before-restore",
        ),
        (
            10 * day + 2 * hour + 55 * minute,
            BackupReason::Manual,
            5_800_000,
            "2026-11-20-0905-manual",
        ),
    ];
    view.backups = dumps
        .into_iter()
        .map(|(ago, reason, size_bytes, stamp)| BackupInfo {
            database: "dump".to_owned(),
            path: folder.join(format!("dump-{stamp}.dump")),
            size_bytes,
            made_ms: now - ago,
            reason: Some(reason),
        })
        .collect();
    view.connection = pendevo_core::api::ConnectionDetails::for_instance(&view.instance, &[]);
    view
}

/// The connection strip screens (2.1c, 2.1cb, 2.1cm, 2.1cr, 2.1cs, 2.1ct, 2.1cu; design
/// updates BD, BG) and the instance name screens (2.1i, 2.1id, 2.1ir; design updates BZ):
/// MongoDB 8.0 and Meilisearch 1.59 join the base instances, stopped unless their screen
/// selects them. 2.1cb has twelve databases, Adminer downloading and no HeidiSQL; 2.1cm runs
/// MongoDB without Compass; 2.1cr and 2.1ir run Redis with a password; 2.1cs and 2.1ct run
/// Meilisearch with the master key on and off, and 2.1cu with it on, its Copy key menu open.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number; other screens get nothing.
/// * `now` - the fixtures' clock.
fn connection_strip_screens(snapshot: &mut Snapshot, screen: &str, now: u64) {
    if !matches!(
        screen,
        "2.1c"
            | "2.1cb"
            | "2.1cm"
            | "2.1cr"
            | "2.1cs"
            | "2.1ct"
            | "2.1cu"
            | "2.1i"
            | "2.1id"
            | "2.1ir"
    ) {
        return;
    }
    let day = 86_400_000;
    let started = Some(now - 3_600_000);
    let mut installed = simple_builds(&[
        (ComponentKind::Mongodb, "8.0.38"),
        (ComponentKind::Meilisearch, "1.59.0"),
    ]);
    snapshot.components.installed.append(&mut installed);
    let mongodb = instance("mongodb-8.0", Engine::Mongodb, "8.0.38", 27018);
    let mongodb = if screen == "2.1cm" {
        let mut view = instance_view(mongodb, ProcessState::Running, started);
        view.disk_bytes = Some(164_000_000);
        view.databases = vec![
            database("shop", 18, Some(now - day)),
            database("analytics", 140, None),
        ];
        view.backups = vec![BackupInfo {
            database: "shop".to_owned(),
            path: view
                .backups_folder
                .join("shop-2026-11-29-1012-manual.archive.gz"),
            size_bytes: 4_200_000,
            made_ms: now - day - 108 * 60_000,
            reason: Some(BackupReason::Manual),
        }];
        view
    } else {
        instance_view(mongodb, ProcessState::Stopped, None)
    };
    let search = if matches!(screen, "2.1cs" | "2.1ct" | "2.1cu") {
        meilisearch_view(screen != "2.1ct", now)
    } else {
        instance_view(
            instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701),
            ProcessState::Stopped,
            None,
        )
    };
    snapshot.instances.extend([mongodb, search]);
    match screen {
        "2.1cb" => {
            snapshot.heidisql = None;
            if let Some(view) = snapshot
                .instances
                .iter_mut()
                .find(|view| view.instance.name == "mysql-8.4")
            {
                view.disk_bytes = Some(1_200_000_000);
                view.databases = twelve_databases(now);
            }
        }
        "2.1cu" => key_on_notice(snapshot, now),
        "2.1cr" | "2.1ir" => {
            if let Some(view) = snapshot
                .instances
                .iter_mut()
                .find(|view| view.instance.name == "redis")
            {
                view.state = ProcessState::Running;
                view.status = InstanceStatus::from_parts(None, &view.state);
                view.started_ms = started;
                view.disk_bytes = Some(2_000_000);
                view.instance.config.password = Secret::protect("kq8-Vt2r-Xw9p-4mZ").ok();
            }
        }
        _ => {}
    }
}

/// Gives the instances of the instance name screens the names and ports of the designs
/// (2.1i, 2.1ig, 2.1id, 2.1ir), which differ from their versions; 2.1ig also has its ten
/// instances.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number; other screens keep their names.
fn name_instances(snapshot: &mut Snapshot, screen: &str) {
    if !matches!(screen, "2.1i" | "2.1ig" | "2.1id" | "2.1ir") {
        return;
    }
    let cache = if screen == "2.1ir" {
        "shop-cache"
    } else {
        "redis-8"
    };
    for view in &mut snapshot.instances {
        let name = match view.instance.name.as_str() {
            "mysql-8.4" => "shop-db",
            "mysql-5.7" => "old-customer-website-copy",
            "postgresql-18" => "blog-pg",
            "redis" => {
                view.instance.port = Port(6380);
                cache
            }
            _ => continue,
        };
        view.instance.name = name.to_owned();
    }
}

/// Sets 2.1cu (design updates BG): Meilisearch 1.59 has its default search key, and the
/// one-time toast says its master key was turned on by the update.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
fn key_on_notice(snapshot: &mut Snapshot, now: u64) {
    let Some(view) = snapshot
        .instances
        .iter_mut()
        .find(|view| view.instance.engine == Engine::Meilisearch)
    else {
        return;
    };
    view.search_key = Some(SearchKeyState::Found);
    let name = view.instance.name.clone();
    snapshot.notices.push(Notice {
        id: 40,
        level: NoticeLevel::Warning,
        text: "Meilisearch 1.59 now needs a key. Copy .env again for the projects that use it."
            .to_owned(),
        at_ms: now,
        action: Some(NoticeAction::CopyMeilisearchEnv(name)),
    });
}

/// Returns the twelve databases of MySQL 8.4 in 2.1cb, by name.
///
/// * `now` - the fixtures' clock.
fn twelve_databases(now: u64) -> Vec<pendevo_core::api::DatabaseInfo> {
    let day = 86_400_000;
    let rows: [(&str, u64, Option<u64>); 12] = [
        ("blog", 12, Some(now - day / 2)),
        ("crm", 48, None),
        ("joomla_demo", 24, None),
        ("laravel_app", 9, Some(now - day / 2)),
        ("legacy_cms", 130, Some(now - 18 * day)),
        ("magento", 410, None),
        ("old_test", 3, Some(now - 2 * day)),
        ("shop", 61, Some(now - day)),
        ("shop_staging", 58, Some(now - day)),
        ("symfony_demo", 6, None),
        ("wordpress", 33, Some(now - 3 * day)),
        ("wp_multisite", 71, None),
    ];
    rows.into_iter()
        .map(|(name, megabytes, backup)| database(name, megabytes, backup))
        .collect()
}

/// The instances of the milestone 30 screens (design updates AE): Redis 8.10 as
/// `redis-8.10` on :6380, and in 1.4d MariaDB 11.8 (stopped) and PostgreSQL 18 (running) too;
/// 1.4e has none. The variants 1.4ds and 1.3js (no design file; design updates AO.10) add
/// Meilisearch 1.59 (running, its master key on in 1.3js).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn linked_instances(snapshot: &mut Snapshot, screen: &str, now: u64) {
    for view in &mut snapshot.instances {
        if view.instance.engine == Engine::Redis {
            view.instance.name = "redis-8.10".to_owned();
            view.instance.port = Port(6380);
        }
    }
    if screen == "1.4ds" || screen == "1.3js" {
        let mut search = instance("meilisearch-1.59", Engine::Meilisearch, "1.59.0", 7701);
        search.config.master_key = screen == "1.3js";
        if screen == "1.3js" {
            search.config.master_key_secret = Secret::protect("fixture-master-key-0123").ok();
        }
        snapshot.instances.push(instance_view(
            search,
            ProcessState::Running,
            Some(now - 3_600_000),
        ));
    }
    match screen {
        "1.4d" | "1.4ds" => {
            snapshot.instances.insert(
                2,
                instance_view(
                    instance("mariadb-11.8", Engine::Mariadb, "11.8.5", 3309),
                    ProcessState::Stopped,
                    None,
                ),
            );
            snapshot.instances.insert(
                3,
                instance_view(
                    instance("postgresql-18", Engine::Postgresql, "18.7", 5433),
                    ProcessState::Running,
                    Some(now - 3_600_000),
                ),
            );
        }
        "1.4e" => snapshot.instances.clear(),
        "1.3j" | "1.3js" => {
            for view in &mut snapshot.instances {
                match view.instance.name.as_str() {
                    "mysql-8.4" => {
                        view.databases = vec![
                            database("joomla_demo", 24, None),
                            database("shop", 61, None),
                            database("old_test", 3, None),
                        ];
                    }
                    "redis-8.10" => {
                        view.state = ProcessState::Running;
                        view.status = InstanceStatus::Running;
                        view.started_ms = Some(now - 3_600_000);
                        view.instance.config.password = Secret::protect("kq8-Vt2r-Xw9p-4mZ").ok();
                    }
                    _ => {}
                }
            }
            for view in &mut snapshot.projects {
                if view.name() == "joomla-demo" {
                    let second = if screen == "1.3js" {
                        "meilisearch-1.59"
                    } else {
                        "redis-8.10"
                    };
                    view.project.start_with = vec!["mysql-8.4".to_owned(), second.to_owned()];
                }
            }
        }
        _ => {}
    }
    refresh_connections(snapshot);
}

/// Works out the connection details of every instance again after a fixture changed it.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn refresh_connections(snapshot: &mut Snapshot) {
    for view in &mut snapshot.instances {
        view.connection =
            pendevo_core::api::ConnectionDetails::for_instance(&view.instance, &view.databases);
    }
}

/// Pins the MySQL instances to installed builds, so lists that name an instance's build
/// folder (the closing view) show one: mysql-8.4 runs `mysql-8.4.11-winx64`, mysql-8.0 runs
/// `mysql-8.0.46-winx64`.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn pin_mysql_instances_to_builds(snapshot: &mut Snapshot) {
    let pins = [("mysql-8.4", "8.4.11"), ("mysql-8.0", "8.0.46")];
    for (name, version) in pins {
        if snapshot
            .components
            .build(ComponentKind::Mysql, version)
            .is_none()
        {
            let folder_name = download_folder_name(ComponentKind::Mysql, version);
            let build = installed_build(ComponentKind::Mysql, version, &folder_name, 260);
            snapshot.components.installed.push(build);
        }
        let id = build_id(snapshot, ComponentKind::Mysql, version);
        for view in &mut snapshot.instances {
            if view.instance.name == name {
                view.instance.version = id.clone();
            }
        }
    }
}
