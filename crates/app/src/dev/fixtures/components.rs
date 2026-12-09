//! Fixtures of the Components screens (3.2, 3.3): installed builds, the catalog, Check for new
//! versions and Install component.

use std::path::PathBuf;

use pendevo_core::api::{InstalledComponent, Snapshot, Task, TaskKind, TaskState};
use pendevo_core::builds::Arch;
use pendevo_core::builds::detect::Health;
use pendevo_core::builds::vcruntime::VcRuntime;
use pendevo_core::catalog::{ComponentKind, Release};
use pendevo_core::project::Runtime;

use super::builders::{installed_build, release};

/// The Components screens: what is installed and used, the catalog, and PHP 8.2 downloading.
///
/// * `snapshot` - the snapshot to change.
/// * `now` - the fixtures' clock.
pub(super) fn components(snapshot: &mut Snapshot, now: u64) {
    let mut builds = installed_builds();
    for build in &mut builds {
        mark_build(build);
    }
    for view in &mut snapshot.projects {
        let folder_name = match view.name() {
            "shop-api" => "php-8.4.15-nts-Win32-vs17-x64",
            "crm-laravel" => "php84-custom-pecl",
            "joomla-demo" | "blog-wp" => "php-8.3.14-nts-Win32-vs17-x64",
            "wp-test" => "php-8.2.29-nts-Win32-vs17-x64",
            "legacy-site" => "php-7.4.33-nts-Win32-vc15-x64",
            _ => continue,
        };
        let id = builds
            .iter()
            .find(|build| build.folder_name == folder_name)
            .and_then(|build| build.id.clone());
        if let (Runtime::Php(php), Some(id)) = (&mut view.project.runtime, id) {
            php.php = id;
        }
        view.project.xdebug = view.name() == "joomla-demo";
    }
    snapshot.components.installed = builds;
    snapshot.components.bin = PathBuf::from("D:\\PenDevo\\data\\bin");
    snapshot.components.catalog = catalog();
    snapshot.components.checked_at = Some((now - (2 * 60 + 48) * 60_000) / 1000);
}

/// Returns the builds the Components screens list, before they are marked used.
///
/// Returns the installed builds.
fn installed_builds() -> Vec<InstalledComponent> {
    let php = ComponentKind::Php;
    vec![
        installed_build(php, "8.5.13", "php-8.5.13-nts-Win32-vs17-x64", 36),
        installed_build(php, "8.4.16", "php-8.4.16-nts-Win32-vs17-x64", 34),
        installed_build(php, "8.4.15", "php-8.4.15-nts-Win32-vs17-x64", 33),
        installed_build(php, "8.4.15", "php84-custom-pecl", 35),
        installed_build(php, "8.3.14", "php-8.3.14-nts-Win32-vs17-x64", 32),
        installed_build(php, "8.2.29", "php-8.2.29-nts-Win32-vs17-x64", 31),
        installed_build(php, "7.4.33", "php-7.4.33-nts-Win32-vc15-x64", 27),
        installed_build(php, "5.6.40", "php-5.6.40-nts-Win32-VC11-x86", 18),
        installed_build(php, "", "xampp", 212),
        installed_build(
            ComponentKind::Apache,
            "2.4.71",
            "httpd-2.4.71-250101-win64-VS18",
            64,
        ),
        installed_build(ComponentKind::Nginx, "1.30.8", "nginx-1.30.8", 4),
        installed_build(ComponentKind::Mysql, "8.4.11", "mysql-8.4.11-winx64", 260),
        installed_build(ComponentKind::Mysql, "8.0.46", "mysql-8.0.46-winx64", 250),
        installed_build(
            ComponentKind::Redis,
            "8.10.1",
            "Redis-8.10.1-Windows-x64-cygwin",
            6,
        ),
        installed_build(ComponentKind::Node, "24.11.0", "node-v24.11.0-win-x64", 88),
        installed_build(ComponentKind::Node, "22.21.1", "node-v22.21.1-win-x64", 84),
        installed_build(ComponentKind::Bun, "1.3.2", "bun-windows-x64-1.3.2", 110),
        installed_build(ComponentKind::Mailpit, "1.27.10", "mailpit-1.27.10", 22),
        installed_build(ComponentKind::Composer, "2.8.12", "composer-2.8.12", 3),
        installed_build(ComponentKind::Adminer, "5.4.1", "adminer-5.4.1", 1),
        installed_build(ComponentKind::Adminer, "5.3.0", "adminer-5.3.0", 1),
    ]
}

/// Marks which projects, instances and services use a build of the Components screens, and
/// the builds that were added by hand, have Xdebug or cannot run.
///
/// * `build` - the build to mark.
fn mark_build(build: &mut InstalledComponent) {
    let users: &[&str] = match build.folder_name.as_str() {
        "php-8.4.15-nts-Win32-vs17-x64" => &["shop-api"],
        "php84-custom-pecl" => &["crm-laravel"],
        "php-8.3.14-nts-Win32-vs17-x64" => &["joomla-demo", "blog-wp"],
        "php-8.2.29-nts-Win32-vs17-x64" => &["wp-test"],
        "php-7.4.33-nts-Win32-vc15-x64" => &["legacy-site"],
        "httpd-2.4.71-250101-win64-VS18" => &["joomla-demo", "blog-wp", "legacy-site"],
        "nginx-1.30.8" => &["shop-api", "wp-test", "crm-laravel"],
        "node-v24.11.0-win-x64" => &["docs-vite"],
        "node-v22.21.1-win-x64" => &["shop-next"],
        "bun-windows-x64-1.3.2" => &["api-bun", "landing-nuxt"],
        _ => &[],
    };
    build.used_by_projects = users.iter().map(|name| (*name).to_owned()).collect();
    match build.folder_name.as_str() {
        "php84-custom-pecl" => {
            build.added_by_hand = true;
            build.xdebug = Some("3.4.7".to_owned());
        }
        "php-8.4.16-nts-Win32-vs17-x64"
        | "php-8.4.15-nts-Win32-vs17-x64"
        | "php-8.3.14-nts-Win32-vs17-x64" => build.xdebug = Some("3.4.7".to_owned()),
        "php-5.6.40-nts-Win32-VC11-x86" => {
            build.id = None;
            build.build = "NTS x86".to_owned();
            build.health = Health::CantRun {
                dll: "msvcr110.dll".to_owned(),
                runtime: VcRuntime::Vc2012,
                arch: Arch::X86,
            };
        }
        "xampp" => {
            build.id = None;
            build.build = String::new();
            build.health = Health::NotRecognised {
                reason: "no php-cgi.exe inside".to_owned(),
            };
        }
        "mysql-8.4.11-winx64" => build.used_by_instances = vec!["mysql-8.4".to_owned()],
        "mysql-8.0.46-winx64" => build.used_by_instances = vec!["mysql-8.0".to_owned()],
        "Redis-8.10.1-Windows-x64-cygwin" => build.used_by_instances = vec!["redis".to_owned()],
        "nginx-1.30.8" => build.used_by_proxy = true,
        _ => {}
    }
}

/// Returns the catalog of the Components screens.
///
/// Returns the releases.
fn catalog() -> Vec<Release> {
    let mut catalog = vec![
        release(ComponentKind::Php, "8.5.13", "NTS x64", 36, false),
        release(ComponentKind::Php, "8.4.16", "NTS x64", 34, false),
        release(ComponentKind::Php, "8.4.15", "NTS x64", 32, false),
        release(ComponentKind::Php, "8.3.14", "NTS x64", 31, false),
        release(ComponentKind::Php, "8.2.29", "NTS x64", 29, false),
        release(ComponentKind::Php, "8.1.33", "NTS x64", 28, false),
        release(ComponentKind::Php, "8.0.30", "NTS x64", 27, false),
        release(ComponentKind::Php, "7.4.33", "NTS x64", 25, false),
        release(ComponentKind::Apache, "2.4.71", "VS18 x64", 12, false),
        release(ComponentKind::Nginx, "1.30.8", "stable", 2, false),
        release(ComponentKind::Nginx, "1.31.10", "mainline", 2, false),
        release(ComponentKind::Mysql, "8.4.11", "x64", 260, true),
        release(ComponentKind::Mysql, "8.0.46", "x64", 250, false),
        release(ComponentKind::Redis, "8.10.1", "x64", 6, false),
        release(ComponentKind::Node, "24.11.0", "x64", 33, true),
        release(ComponentKind::Bun, "1.3.2", "x64", 40, false),
        release(ComponentKind::Mailpit, "1.27.10", "x64", 12, false),
        release(ComponentKind::Composer, "2.8.12", "phar", 3, false),
        release(ComponentKind::CaBundle, "2026-11-05", "pem", 1, false),
    ];
    for entry in &mut catalog {
        match (entry.kind, entry.version.as_str()) {
            (ComponentKind::Php, "8.0.30") | (ComponentKind::Php, "7.4.33") => {
                entry.end_of_life_mark = true;
            }
            (ComponentKind::Php, "8.2.29") => {
                entry.urls = vec![
                    "https://windows.php.net/downloads/releases/php-8.2.29-nts-Win32-vs16-x64.zip"
                        .to_owned(),
                ];
            }
            (ComponentKind::Mysql, "8.0.46") => entry.note = Some("last 8.0 release".to_owned()),
            (ComponentKind::Bun, _) => entry.note = Some("latest release".to_owned()),
            (ComponentKind::Composer, _) => entry.note = Some("latest stable".to_owned()),
            _ => {}
        }
    }
    catalog
}

/// Adds two Git builds for the Git tab: the newest, on the Terminal PATH, and one of an older
/// line that is past its end of life, with their catalog entries.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn git_builds(snapshot: &mut Snapshot) {
    let mut newest = installed_build(ComponentKind::Git, "2.56.1.2", "Git-2.56.1.2-64-bit", 347);
    newest.on_terminal_path = true;
    let older = installed_build(ComponentKind::Git, "2.55.0.5", "Git-2.55.0.5-64-bit", 318);
    snapshot.components.installed.push(newest);
    snapshot.components.installed.push(older);
    let mut line = release(ComponentKind::Git, "2.55.0.5", "64-bit", 117, false);
    line.end_of_life_mark = true;
    line.archived = true;
    snapshot.components.catalog.push(release(
        ComponentKind::Git,
        "2.56.1.2",
        "64-bit",
        208,
        false,
    ));
    snapshot.components.catalog.push(line);
}

/// Adds the newest patch of every Node.js major from 10 up for 3.3d, as a Check for new
/// versions finds them on 2026-12-03: 22, 24 and 26 are listed, the others are archived and
/// past their end of life.
///
/// * `snapshot` - the snapshot to change.
pub(super) fn node_majors(snapshot: &mut Snapshot) {
    for entry in &mut snapshot.components.catalog {
        if entry.kind == ComponentKind::Node {
            entry.build = "win x64".to_owned();
        }
    }
    let majors: [(&str, Option<&str>); 17] = [
        ("26.14.0", Some("Lithium")),
        ("25.9.0", None),
        ("24.23.0", Some("Krypton")),
        ("23.11.1", None),
        ("22.23.5", Some("Jod")),
        ("21.7.3", None),
        ("20.20.2", Some("Iron")),
        ("19.9.0", None),
        ("18.20.8", Some("Hydrogen")),
        ("17.9.1", None),
        ("16.20.2", Some("Gallium")),
        ("15.14.0", None),
        ("14.21.3", Some("Fermium")),
        ("13.14.0", None),
        ("12.22.12", Some("Erbium")),
        ("11.15.0", None),
        ("10.24.1", Some("Dubnium")),
    ];
    for (version, code_name) in majors {
        let listed = ["26.", "24.", "22."]
            .iter()
            .any(|major| version.starts_with(major));
        let mut entry = release(
            ComponentKind::Node,
            version,
            "win x64",
            30,
            code_name.is_some(),
        );
        entry.note = code_name.map(|name| name.to_owned());
        entry.archived = !listed;
        entry.end_of_life_mark = !listed;
        entry.urls = vec![format!(
            "https://nodejs.org/dist/v{version}/node-v{version}-win-x64.zip"
        )];
        snapshot.components.catalog.push(entry);
    }
}

/// Fills in Check for new versions (roadmap 22.8a): for 3.2c a check that has read 5 of its
/// 14 sources, for 3.2d one that has ended with MariaDB's source out of reach.
///
/// * `snapshot` - the snapshot to fill in.
/// * `running` - the check still runs (3.2c).
pub(super) fn version_check(snapshot: &mut Snapshot, running: bool) {
    use pendevo_core::api::{SourceCheck, SourceState, VersionCheck};
    use pendevo_core::catalog::refresh::REFRESHED_KINDS;
    let done = |new: &[&str], newest: &str, millis: u64| SourceState::Done {
        new_versions: new.iter().map(|version| (*version).to_owned()).collect(),
        newest: Some(newest.to_owned()),
        millis,
    };
    let mut results: Vec<(ComponentKind, SourceState)> = vec![
        (ComponentKind::Php, done(&[], "8.5.13", 820)),
        (ComponentKind::Redis, done(&[], "8.4.0", 640)),
        (
            ComponentKind::Node,
            done(&["24.12.0", "22.21.1"], "25.2.1", 1240),
        ),
        (ComponentKind::Mailpit, done(&["1.28.1"], "1.28.1", 700)),
        (ComponentKind::Composer, done(&[], "2.9.2", 930)),
    ];
    if !running {
        results.extend([
            (ComponentKind::Bun, done(&["1.3.4"], "1.3.4", 1610)),
            (ComponentKind::Adminer, done(&[], "5.4.1", 590)),
            (ComponentKind::Cloudflared, done(&[], "2025.11.1", 610)),
            (ComponentKind::Mongosh, done(&[], "2.5.10", 650)),
            (ComponentKind::Git, done(&[], "2.52.0", 1020)),
            (ComponentKind::Meilisearch, done(&[], "1.28.2", 990)),
            (ComponentKind::Mongodb, done(&[], "8.2.2", 1430)),
            (ComponentKind::MongodbTools, done(&[], "100.13.0", 1380)),
            (
                ComponentKind::Mariadb,
                SourceState::Failed {
                    reason: "Cannot download https://downloads.mariadb.org/rest-api/mariadb/: \
                             the server sent nothing for 30 seconds. Check the internet \
                             connection and try again."
                        .to_owned(),
                    offline: true,
                    millis: 30_000,
                },
            ),
        ]);
    }
    let mut sources: Vec<SourceCheck> = results
        .into_iter()
        .map(|(kind, state)| SourceCheck {
            kind,
            run: 1,
            state,
        })
        .collect();
    for kind in REFRESHED_KINDS {
        if !sources.iter().any(|source| source.kind == kind) {
            sources.push(SourceCheck {
                kind,
                run: 1,
                state: SourceState::Checking,
            });
        }
    }
    snapshot.components.check = VersionCheck {
        run: 1,
        running: if running {
            REFRESHED_KINDS.to_vec()
        } else {
            Vec::new()
        },
        sources,
    };
    snapshot.components.refreshing = running;
    if running {
        snapshot.tasks.push(Task {
            id: 70,
            kind: TaskKind::RefreshCatalog,
            step: "Checking for new versions".to_owned(),
            done_bytes: 0,
            total_bytes: None,
            state: TaskState::Running,
        });
    }
}

/// Adds the archived PHP builds of Install component: 8.5.8 to 8.5.12 for 3.3 and 3.3c (with
/// 8.5.12 downloading), and the PHP 5.6 builds with only a SHA-1 for 3.3b. The PC has every
/// Visual C++ runtime but 2012 x86.
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - "3.3", "3.3b", "3.3c", "3.3c-cancelling" or "3.3d"; other screens get
///   nothing.
pub(super) fn install_releases(snapshot: &mut Snapshot, screen: &str) {
    if screen == "3.3d" {
        node_majors(snapshot);
        return;
    }
    if !matches!(screen, "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling") {
        return;
    }
    if screen.starts_with("3.3c") {
        snapshot.tasks.push(Task {
            id: 8,
            kind: TaskKind::Install {
                kind: ComponentKind::Php,
                version: "8.5.12".to_owned(),
                arch: pendevo_core::builds::Arch::X64,
            },
            step: "Downloading".to_owned(),
            done_bytes: 15_100_000,
            total_bytes: Some(36_000_000),
            state: TaskState::Running,
        });
    }
    let mut runtimes = Vec::new();
    for runtime in VcRuntime::ALL {
        runtimes.push((runtime, Arch::X64));
        if runtime != VcRuntime::Vc2012 {
            runtimes.push((runtime, Arch::X86));
        }
    }
    snapshot.components.vc_runtimes = runtimes;
    let base = "https://windows.php.net/downloads/releases/archives";
    for patch in (8..=12).rev() {
        let version = format!("8.5.{patch}");
        let mut entry = release(ComponentKind::Php, &version, "NTS x64", 36, false);
        entry.archived = true;
        entry.urls = vec![format!("{base}/php-{version}-nts-Win32-vs17-x64.zip")];
        snapshot.components.catalog.push(entry);
    }
    let old: [(&str, Arch, Option<&str>); 4] = [
        ("5.6.40", Arch::X86, Some("recommended for 5.x")),
        ("5.6.40", Arch::X64, Some("experimental x64 build")),
        ("5.6.39", Arch::X86, None),
        ("5.6.38", Arch::X86, None),
    ];
    for (version, arch, note) in old {
        let mut entry = release(
            ComponentKind::Php,
            version,
            &format!("NTS {} · VC11", arch.label()),
            19,
            false,
        );
        entry.archived = true;
        entry.end_of_life_mark = true;
        entry.arch = arch;
        entry.sha1 = Some("0".repeat(40));
        entry.note = note.map(|text| text.to_owned());
        entry.urls = vec![format!(
            "{base}/php-{version}-nts-Win32-VC11-{}.zip",
            arch.label()
        )];
        snapshot.components.catalog.push(entry);
    }
}

/// The Components screens after the base Components fixtures: the Adminer tab while Adminer
/// is open (3.2a), the Git tab (3.2g), Check for new versions (3.2c, 3.2d) and Install
/// component (3.3 to 3.3d).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
/// * `now` - the fixtures' clock.
pub(super) fn components_screens(snapshot: &mut Snapshot, screen: &str, now: u64) {
    components(snapshot, now);
    match screen {
        "3.2" | "3.3" | "3.3b" | "3.3c" | "3.3c-cancelling" | "3.3d" => {
            install_releases(snapshot, screen);
        }
        // Not a design screen: the Git tab (roadmap milestone 31).
        "3.2g" => git_builds(snapshot),
        "3.2c" | "3.2d" => version_check(snapshot, screen == "3.2c"),
        "3.2a" => {
            // Not a design screen: the Adminer tab while Adminer is open.
            for build in &mut snapshot.components.installed {
                if build.folder_name == "adminer-5.4.1" {
                    build.used_by_adminer = true;
                }
            }
        }
        _ => {}
    }
}
