//! The `pendevo` command against a real engine served on a test-only pipe (roadmap 22.2): an
//! empty data folder with one PHP project, `shop`, and no components installed, so a start
//! fails the way a missing build does. The tests never open or meet a real PenDevo.

#![cfg(windows)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use pendevo_cli::{Setup, exit, run};
use pendevo_core::api::CoreHandle;
use pendevo_core::command_pipe::{PipeServer, serve_named};
use pendevo_core::engine;
use pendevo_core::paths::Paths;
use pendevo_core::project::Project;
use pendevo_core::recycle_bin::{RecycleBin, Recycled};
use serde_json::Value;

/// An engine with the project `shop` and its command pipe.
struct Engine {
    _core: CoreHandle,
    _server: PipeServer,
    pipe: String,
    root: PathBuf,
    /// The engine's Recycle Bin: a folder in the test's root, never the real one.
    bin: Arc<TestBin>,
}

/// A Recycle Bin for the tests: moves a folder into `<root>\recycle-bin`, or refuses.
struct TestBin {
    folder: PathBuf,
    refuse: AtomicBool,
}

impl RecycleBin for TestBin {
    fn recycle(&self, folder: &Path) -> Recycled {
        if self.refuse.load(Ordering::SeqCst) {
            return Recycled::Refused("it is too large for the Recycle Bin".to_owned());
        }
        std::fs::create_dir_all(&self.folder).unwrap();
        std::fs::rename(folder, self.folder.join(folder.file_name().unwrap())).unwrap();
        Recycled::Moved
    }

    fn delete_permanently(&self, folder: &Path) -> Result<(), String> {
        std::fs::remove_dir_all(folder).map_err(|error| error.to_string())
    }
}

/// What one run of the command printed and returned.
struct Ran {
    code: u32,
    out: String,
    err: String,
}

impl Ran {
    /// Reads stdout as the one JSON document of `--json`.
    fn json(&self) -> Value {
        serde_json::from_str(&self.out).unwrap()
    }
}

impl Engine {
    /// Runs the command in a folder.
    ///
    /// * `line` - the arguments, split at spaces.
    /// * `folder` - the current folder.
    fn run_in(&self, line: &str, folder: PathBuf) -> Ran {
        let setup = Setup {
            pipe: Ok(self.pipe.clone()),
            folder: Some(folder),
            command_exe: None,
            ready_wait: Duration::from_secs(30),
            app_paths: Some(Paths::at(&self.root)),
        };
        run_with(line, &setup)
    }

    /// The project's folder.
    fn shop(&self) -> PathBuf {
        self.root.join("www").join("shop")
    }
}

/// Runs the command with a setup.
///
/// * `line` - the arguments, split at spaces.
/// * `setup` - the setup.
fn run_with(line: &str, setup: &Setup) -> Ran {
    let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(&arguments, setup, &mut out, &mut err);
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// Starts an engine on a fresh root folder with `shop` in `<root>\\www\\shop`, served on a
/// pipe of its own.
///
/// * `name` - a name for the folder and the pipe.
fn start(name: &str) -> Engine {
    start_with(name, serde_json::json!([]), &[])
}

/// Starts an engine as [`start`] does, with database instances (none installed, so they
/// stay stopped) and `shop` starting with some of them.
///
/// * `name` - a name for the folder and the pipe.
/// * `instances` - the instances, as `instances.json` lists them.
/// * `links` - the instances in shop's Start with.
fn start_with(name: &str, instances: Value, links: &[&str]) -> Engine {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cli-{name}-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("www").join("shop");
    std::fs::create_dir_all(folder.join("public")).unwrap();
    let paths = Paths::at(&root);
    paths.create_folders().unwrap();
    let project: Project = serde_json::from_value(serde_json::json!({
        "name": "shop",
        "folder": folder,
        "domain": "shop.localhost",
        "aliases": [],
        "template": "blank",
        "runtime": {
            "kind": "php",
            "php": "8.4.28",
            "web_server": { "kind": "nginx", "version": "1.30.8" },
            "backend_port": 18080,
            "fastcgi_port": 19100,
            "workers": 1
        },
        "start_with": links
    }))
    .unwrap();
    pendevo_core::project::save(paths.data(), &project).unwrap();
    std::fs::write(
        paths.data().join("instances.json"),
        serde_json::json!({ "schema": 1, "instances": instances }).to_string(),
    )
    .unwrap();
    // Downloads go through a proxy that is not there, so no test reaches the internet: a
    // check for new versions fails at once, as it does offline.
    std::fs::write(
        paths.data().join("settings.json"),
        serde_json::json!({ "schema": 1, "download_proxy": "http://127.0.0.1:9" }).to_string(),
    )
    .unwrap();
    let bin = Arc::new(TestBin {
        folder: root.join("recycle-bin"),
        refuse: AtomicBool::new(false),
    });
    let core = engine::start_with_recycle_bin(
        paths,
        Arc::new(|| {}),
        Arc::clone(&bin) as Arc<dyn RecycleBin>,
    )
    .unwrap();
    let pipe = format!(
        "\\\\.\\pipe\\PenDevo-test-cli-{name}-{}-{number}",
        std::process::id()
    );
    let server = serve_named(&pipe, core.clone()).unwrap();
    Engine {
        _core: core,
        _server: server,
        pipe,
        root,
        bin,
    }
}

#[test]
fn list_and_describe_print_tables_and_json() {
    let engine = start("answers");
    let list = engine.run_in("list", engine.root.clone());
    assert_eq!(list.code, exit::OK, "{}{}", list.out, list.err);
    assert!(list.out.starts_with("Projects\nNAME"), "{}", list.out);
    assert!(list.out.contains("http://shop.localhost/"), "{}", list.out);
    assert!(list.out.contains("\nServices\n"), "{}", list.out);

    let list = engine.run_in("list --json", engine.root.clone());
    assert_eq!(list.code, exit::OK);
    let document = list.json();
    assert_eq!(document["ok"], true);
    assert_eq!(document["command"], "list");
    assert_eq!(document["result"]["projects"][0]["name"], "shop");

    // No name: the project of the current folder, also from a folder inside it.
    let inside = engine.shop().join("public");
    let details = engine.run_in("describe", inside.clone());
    assert_eq!(details.code, exit::OK, "{}{}", details.out, details.err);
    assert!(
        details.out.starts_with("Project         shop\n"),
        "{}",
        details.out
    );
    assert!(
        details
            .out
            .contains("Direct URL      http://127.0.0.1:18080/"),
        "{}",
        details.out
    );
    // Roadmap 37.7: the URL rewriting in effect and why.
    assert!(
        details
            .out
            .contains("URL rewriting   Files only (Auto: no front controller found)"),
        "{}",
        details.out
    );
    let details = engine.run_in("describe --json", inside);
    assert_eq!(
        details.json()["result"]["direct_url"],
        "http://127.0.0.1:18080/"
    );
    assert_eq!(
        details.json()["result"]["url_rewriting"],
        serde_json::json!({
            "setting": "auto",
            "mode": "files-only",
            "reason": "no front controller found"
        })
    );

    let named = engine.run_in("describe SHOP --json", engine.root.clone());
    assert_eq!(named.code, exit::OK, "{}", named.out);
}

#[test]
fn a_folder_outside_every_project_and_an_unknown_name_are_not_found() {
    let engine = start("missing");
    let outside = engine.run_in("describe", engine.root.join("www"));
    assert_eq!(outside.code, exit::NOT_FOUND);
    assert!(outside.out.is_empty(), "{}", outside.out);
    assert!(
        outside.err.starts_with("Error: No PenDevo project holds"),
        "{}",
        outside.err
    );
    assert!(outside.err.contains("pendevo list"), "{}", outside.err);

    let unknown = engine.run_in("start blog --json", engine.shop());
    assert_eq!(unknown.code, exit::NOT_FOUND);
    let document = unknown.json();
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit_code"], 4);
    assert_eq!(document["error"]["kind"], "not_found");
    assert!(
        unknown.err.is_empty(),
        "--json prints no progress: {}",
        unknown.err
    );
}

#[test]
fn a_failed_start_exits_with_one_and_a_stop_of_everything_works() {
    let engine = start("control");
    let started = engine.run_in("start --timeout 30", engine.shop());
    assert_eq!(started.code, exit::FAILED, "{}{}", started.out, started.err);
    assert!(started.err.starts_with("Starting shop"), "{}", started.err);
    assert!(
        started.out.contains("shop  project  crashed"),
        "{}",
        started.out
    );
    assert!(
        started.out.contains("pendevo start shop"),
        "{}",
        started.out
    );

    let started = engine.run_in("start shop --json --timeout 30", engine.root.clone());
    assert_eq!(started.code, exit::FAILED);
    let document = started.json();
    assert_eq!(document["ok"], false);
    assert_eq!(document["error"]["kind"], "failed");
    assert_eq!(document["result"]["targets"][0]["name"], "shop");

    let stopped = engine.run_in("stop --all", engine.root.clone());
    assert_eq!(stopped.code, exit::OK, "{}{}", stopped.out, stopped.err);
    assert!(
        stopped.out.contains("shop  project  stopped"),
        "{}",
        stopped.out
    );

    let off = engine.run_in("poweroff --yes --json", engine.root.clone());
    assert_eq!(off.code, exit::OK, "{}", off.out);
    assert_eq!(off.json()["result"]["action"], "poweroff");
}

#[test]
fn without_a_running_app_the_command_says_what_to_do() {
    let setup = Setup {
        pipe: Ok(format!(
            "\\\\.\\pipe\\PenDevo-test-cli-none-{}",
            std::process::id()
        )),
        folder: None,
        command_exe: None,
        ready_wait: Duration::from_secs(1),
        app_paths: None,
    };
    let list = run_with("list", &setup);
    assert_eq!(list.code, exit::UNREACHABLE);
    assert!(list.err.contains("PenDevo is not running"), "{}", list.err);
    assert!(list.err.contains("run the command again"), "{}", list.err);

    // A command exe with no pendevo.exe next to it says where it looked.
    let lonely = Setup {
        command_exe: Some(
            std::env::temp_dir()
                .join("no-app-here")
                .join("pendevo-cli.exe"),
        ),
        ..setup.clone()
    };
    let list = run_with("list --json", &lonely);
    assert_eq!(list.code, exit::UNREACHABLE);
    let message = list.json()["error"]["message"].as_str().unwrap().to_owned();
    assert!(message.contains("cannot find pendevo.exe"), "{message}");
    assert!(message.contains("no-app-here"), "{message}");

    // version and help need no app.
    let version = run_with("version", &setup);
    assert_eq!(version.code, exit::OK);
    assert!(
        version.out.contains("PenDevo is not running."),
        "{}",
        version.out
    );
    // version --json: the release day and the old flag (roadmap 36.4); a test build has no
    // release day, so it is null and the build never counts as old.
    let version = run_with("version --json", &setup);
    assert_eq!(version.code, exit::OK);
    let result = &version.json()["result"];
    assert_eq!(
        result["release_date"],
        serde_json::json!(pendevo_core::update::age::release_date())
    );
    assert_eq!(
        result["old"],
        serde_json::json!(
            pendevo_core::update::age::BuildAge::at(
                pendevo_core::update::age::release_date(),
                pendevo_core::clock::now_ms()
            )
            .is_some_and(|age| age.old)
        )
    );
    // A test data folder has no update check that found the newest release.
    assert_eq!(result["up_to_date_checked"], serde_json::json!(false));
    assert!(result.get("command_version").is_some(), "{result}");
    let help = run_with("help", &setup);
    assert_eq!(help.code, exit::OK);
    assert!(help.out.contains("Exit codes:"), "{}", help.out);

    // help --json: the whole command map in the usual envelope (roadmap 22.14).
    let map = run_with("help --json", &setup);
    assert_eq!(map.code, exit::OK);
    let document = map.json();
    assert_eq!(document["ok"], true);
    assert_eq!(document["command"], "help");
    assert_eq!(document["exit_code"], 0);
    let commands = document["result"]["commands"].as_array().unwrap();
    assert!(
        commands
            .iter()
            .any(|command| command["command"] == "db restore")
    );
    assert!(
        document["result"]["more"]
            .as_str()
            .unwrap()
            .contains("pendevo help ai")
    );
    // Printed on one line, and short enough for an AI tool to read in one call.
    assert_eq!(map.out.trim_end().lines().count(), 1);
    assert!(map.out.len() < 22_000, "{} bytes", map.out.len());
    let one = run_with("help db create --json", &setup).json();
    assert_eq!(one["result"]["command"], "db create");
    assert!(
        one["result"]["text"]
            .as_str()
            .unwrap()
            .starts_with("pendevo db create")
    );

    let wrong = run_with("dance", &setup);
    assert_eq!(wrong.code, exit::USAGE);
    assert!(wrong.err.contains("Unknown command"), "{}", wrong.err);
}

#[test]
fn logs_print_the_last_lines_of_a_name_or_the_current_project() {
    let engine = start("logs");
    let logs = engine.run_in("logs --tail 5", engine.shop());
    assert_eq!(logs.code, exit::OK, "{}{}", logs.out, logs.err);
    assert!(logs.out.is_empty(), "{}", logs.out);
    assert!(logs.err.contains("No log lines yet"), "{}", logs.err);

    let logs = engine.run_in("logs proxy --json", engine.root.clone());
    assert_eq!(logs.code, exit::OK, "{}", logs.out);
    let document = logs.json();
    assert_eq!(document["command"], "logs");
    assert!(document["result"]["lines"].is_array(), "{}", logs.out);

    let unknown = engine.run_in("logs blog", engine.root.clone());
    assert_eq!(unknown.code, exit::NOT_FOUND);
    assert!(unknown.err.contains("pendevo list"), "{}", unknown.err);

    // A follow prints JSON lines, so even its error is one line.
    let followed = engine.run_in("logs blog -f --json", engine.root.clone());
    assert_eq!(followed.code, exit::NOT_FOUND);
    assert_eq!(
        followed.out.trim_end().lines().count(),
        1,
        "{}",
        followed.out
    );
    assert_eq!(followed.json()["error"]["kind"], "not_found");
}

#[test]
fn exec_names_a_missing_build_and_how_to_get_it() {
    let engine = start("exec");
    let npm = engine.run_in("npm -v", engine.shop().join("public"));
    assert_eq!(npm.code, exit::FAILED, "{}{}", npm.out, npm.err);
    assert!(
        npm.err.starts_with("Error: shop has no Node.js"),
        "{}",
        npm.err
    );
    assert!(npm.err.contains("Runtime tab"), "{}", npm.err);

    let composer = engine.run_in("--json composer --version", engine.shop());
    assert_eq!(composer.code, exit::FAILED);
    let document = composer.json();
    assert_eq!(document["command"], "composer");
    assert_eq!(document["error"]["kind"], "no_build");
    assert!(
        document["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Components page"),
        "{}",
        composer.out
    );

    // The project's PHP build is not installed: the terminal's own message.
    let php = engine.run_in("php -v", engine.shop());
    assert_eq!(php.code, exit::FAILED, "{}{}", php.out, php.err);
    assert!(
        php.err.contains("Cannot prepare the environment of shop"),
        "{}",
        php.err
    );

    // Outside every project: the Settings › Defaults builds, and none is installed here.
    let outside = engine.run_in("php -v", engine.root.clone());
    assert_eq!(outside.code, exit::FAILED, "{}{}", outside.out, outside.err);
    assert!(
        outside.err.contains("No PHP is installed"),
        "{}",
        outside.err
    );

    let unknown = engine.run_in("exec --project blog -- git status", engine.shop());
    assert_eq!(unknown.code, exit::NOT_FOUND);
    assert!(
        unknown.err.contains("no project named blog"),
        "{}",
        unknown.err
    );
}

#[test]
fn describe_hides_database_passwords_unless_show_secrets() {
    let secret = pendevo_core::databases::secret::Secret::protect("Root-123").unwrap();
    let instances = serde_json::json!([
        {
            "name": "mysql-8.4", "engine": "mysql", "version": "8.4.7", "port": 13306,
            "root_password": secret
        }
    ]);
    let engine = start_with("secrets", instances, &["mysql-8.4"]);
    let mask = pendevo_core::databases::connection::MASK;

    let text = engine.run_in("describe shop", engine.root.clone());
    assert_eq!(text.code, exit::OK, "{}{}", text.out, text.err);
    assert!(!text.out.contains("Root-123"), "{}", text.out);
    assert!(
        text.out.contains(&format!("Password   {mask}\n")),
        "{}",
        text.out
    );
    assert!(
        text.out
            .ends_with("\nPasswords are hidden. Add --show-secrets to print them.\n"),
        "{}",
        text.out
    );

    let hidden = engine.run_in("describe shop --json", engine.root.clone());
    assert!(!hidden.out.contains("Root-123"), "{}", hidden.out);
    let result = &hidden.json()["result"];
    assert_eq!(result["secrets_hidden"], true);
    assert_eq!(result["databases"][0]["password"], mask);
    assert_eq!(
        result["databases"][0]["url"],
        format!("mysql://root:{mask}@127.0.0.1:13306/")
    );

    let shown = engine.run_in("describe shop --json --show-secrets", engine.root.clone());
    let result = &shown.json()["result"];
    assert_eq!(result["secrets_hidden"], false);
    assert_eq!(result["databases"][0]["password"], "Root-123");
    assert_eq!(
        result["databases"][0]["url"],
        "mysql://root:Root-123@127.0.0.1:13306/"
    );
    let shown = engine.run_in("describe shop --show-secrets", engine.root.clone());
    assert!(shown.out.contains("Password   Root-123\n"), "{}", shown.out);
    assert!(!shown.out.contains("Passwords are hidden"), "{}", shown.out);
}

#[test]
fn db_commands_name_the_instance_and_say_how_to_start_it() {
    let instances = serde_json::json!([
        { "name": "mysql-8.4", "engine": "mysql", "version": "8.4.7", "port": 13306 },
        { "name": "pg-18", "engine": "postgresql", "version": "18.1", "port": 15433 },
        { "name": "redis-8", "engine": "redis", "version": "8.10.2", "port": 16379 }
    ]);
    let engine = start_with("db", instances, &["redis-8", "mysql-8.4"]);

    // Every instance with databases, the stopped ones with how to start them.
    let list = engine.run_in("db list", engine.root.clone());
    assert_eq!(list.code, exit::OK, "{}{}", list.out, list.err);
    assert!(
        list.out
            .starts_with("mysql-8.4 (MySQL 8.4.7, port 13306): stopped\n"),
        "{}",
        list.out
    );
    assert!(
        list.out
            .contains("pg-18 is stopped. Run `pendevo start pg-18`, then run the command again."),
        "{}",
        list.out
    );
    assert!(!list.out.contains("redis-8"), "{}", list.out);
    let list = engine.run_in("db list mysql-8.4 --json", engine.root.clone());
    let document = list.json();
    assert_eq!(document["command"], "db list");
    assert_eq!(document["result"]["instances"][0]["status"], "stopped");
    assert!(document["result"]["instances"][0]["note"].is_string());
    let redis = engine.run_in("db list redis-8 --json", engine.root.clone());
    assert_eq!(redis.code, exit::FAILED);
    assert_eq!(redis.json()["error"]["kind"], "refused");

    // In the project folder the instance is shop's only database instance: it is stopped.
    let create = engine.run_in("db create blog --user blog", engine.shop());
    assert_eq!(create.code, exit::FAILED, "{}{}", create.out, create.err);
    assert!(
        create.err.starts_with("Creating database blog"),
        "{}",
        create.err
    );
    assert!(
        create
            .err
            .contains("Error: mysql-8.4 is stopped. Run `pendevo start mysql-8.4`"),
        "{}",
        create.err
    );

    // Outside every project the instance must be named.
    let outside = engine.run_in("db backup blog --json", engine.root.clone());
    assert_eq!(outside.code, exit::NOT_FOUND, "{}", outside.out);
    let message = outside.json()["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(message.contains("--instance NAME"), "{message}");

    let unknown = engine.run_in("db backup blog --instance nope --json", engine.shop());
    assert_eq!(unknown.code, exit::NOT_FOUND);
    let meili = engine.run_in("db create blog --instance redis-8", engine.shop());
    assert_eq!(meili.code, exit::FAILED);
    assert!(
        meili.err.contains("Redis has no databases"),
        "{}",
        meili.err
    );

    // A drop without --yes is a usage error and asks for nothing.
    let drop = engine.run_in("db drop blog --instance mysql-8.4 --json", engine.shop());
    assert_eq!(drop.code, exit::USAGE);
    let message = drop.json()["error"]["message"].as_str().unwrap().to_owned();
    assert!(message.contains("--yes"), "{message}");

    // Backups are listed from the instance's folder, also while it is stopped.
    let folder = Paths::at(&engine.root).instance_backups("mysql-8.4");
    std::fs::create_dir_all(&folder).unwrap();
    let manual = "shop-2026-12-01-0900-manual.sql.gz";
    std::fs::write(folder.join(manual), b"x").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(
        folder.join("shop-2026-12-05-0930-before-restore.sql.gz"),
        b"xy",
    )
    .unwrap();
    let backups = engine.run_in("db backups shop", engine.shop());
    assert_eq!(backups.code, exit::OK, "{}{}", backups.out, backups.err);
    assert!(
        backups
            .out
            .contains("2026-12-05 09:30  Before restore  2 B"),
        "{}",
        backups.out
    );
    let backups = engine.run_in("db backups --json", engine.shop()).json();
    assert_eq!(
        backups["result"]["backups"][1]["kind"], "manual",
        "{backups}"
    );
    assert_eq!(backups["result"]["backups"][1]["file"], manual, "{backups}");

    // A restore needs --yes and a backup; the stopped instance is refused before anything.
    let restore = engine.run_in("db restore shop --latest", engine.shop());
    assert_eq!(restore.code, exit::USAGE, "{}", restore.err);
    let restore = engine.run_in("db restore blog --latest --yes", engine.shop());
    assert_eq!(restore.code, exit::NOT_FOUND, "{}", restore.err);
    assert!(restore.err.contains("no backup of blog"), "{}", restore.err);
    let restore = engine.run_in("db restore shop --latest --yes", engine.shop());
    assert_eq!(restore.code, exit::FAILED, "{}", restore.err);
    assert!(
        restore.err.contains("mysql-8.4 is stopped"),
        "{}",
        restore.err
    );

    // --delete removes one backup of the instance, and nothing outside its folder.
    let outside = engine.root.join("other.sql.gz");
    std::fs::write(&outside, b"x").unwrap();
    let refused = engine.run_in(
        "db backups --delete ..\\..\\other.sql.gz --yes",
        engine.shop(),
    );
    assert_eq!(refused.code, exit::FAILED, "{}", refused.err);
    assert!(outside.is_file());
    let deleted = engine.run_in(
        &format!("db backups --delete {manual} --yes"),
        engine.shop(),
    );
    assert_eq!(deleted.code, exit::OK, "{}{}", deleted.out, deleted.err);
    assert_eq!(deleted.out, format!("Deleted the backup {manual}.\n"));
    assert!(!folder.join(manual).exists());
}

/// Makes a folder with files in the engine's root, for create.
///
/// * `engine` - the engine.
/// * `name` - the folder name.
/// * `files` - the file names and their text.
fn fixture(engine: &Engine, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = engine.root.join("code").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    for (file, text) in files {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

/// The files of a Laravel-like repo: composer.json with a PHP range and an extension,
/// `.env.example` naming MySQL, a Redis cache and SMTP mail (Mailpit), a `docker-compose.yml` with versions and
/// a service PenDevo does not provide, and rewrite rules in `public/.htaccess`.
const LARAVEL_REPO: [(&str, &str); 7] = [
    (
        "composer.json",
        r#"{"require":{"php":"^8.2","ext-redis":"*","ext-mbstring":"*","ext-json":"*"}}"#,
    ),
    ("artisan", "<?php\n"),
    ("public/index.php", "<?php\n"),
    (
        "public/.htaccess",
        "<IfModule mod_rewrite.c>\n    RewriteEngine On\n    RewriteRule ^ index.php [L]\n</IfModule>\n",
    ),
    (
        ".env.example",
        "APP_NAME=Shop\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3306\nDB_DATABASE=shop_db\nDB_USERNAME=root\nDB_PASSWORD=\n\nCACHE_STORE=redis\nREDIS_HOST=127.0.0.1\nMAIL_MAILER=smtp\nMAIL_HOST=127.0.0.1\n",
    ),
    (
        "docker-compose.yml",
        "services:\n  mysql:\n    image: 'mysql/mysql-server:8.4'\n  redis:\n    image: redis:alpine\n  search:\n    image: elasticsearch:8.11.0\n",
    ),
    (
        "package.json",
        r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"^7"}}"#,
    ),
];

#[test]
fn create_dry_run_reads_a_laravel_repo_and_says_where_each_choice_came_from() {
    let engine = start("create-repo");
    let folder = fixture(&engine, "shop-repo", &LARAVEL_REPO);
    let ran = engine.run_in("create --dry-run --write-env --json", folder.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["created"], false, "{plan}");
    let builds = plan["builds"].as_array().unwrap();
    assert_eq!(builds[0]["component"], "PHP", "{plan}");
    assert_eq!(builds[0]["from"], "composer.json require ^8.2", "{plan}");
    assert!(
        builds[0]["version"].as_str().unwrap().starts_with("8."),
        "{plan}"
    );
    assert_eq!(builds[0]["download"], true, "{plan}");
    assert_eq!(builds[1]["component"], "Apache", "{plan}");
    assert_eq!(
        builds[1]["from"], "public/.htaccess rewrite rules",
        "{plan}"
    );
    assert_eq!(builds[2]["component"], "Node.js", "{plan}");
    assert_eq!(plan["package_manager"]["value"], "npm", "{plan}");
    assert_eq!(plan["package_manager"]["from"], "default", "{plan}");
    let extensions = plan["extensions"].as_array().unwrap();
    let action = |name: &str| {
        extensions
            .iter()
            .find(|extension| extension["name"] == name)
            .map(|extension| extension["action"].clone())
    };
    assert_eq!(action("json"), Some("built in".into()), "{plan}");
    assert_eq!(action("redis"), Some("after download".into()), "{plan}");
    let services = plan["services"].as_array().unwrap();
    assert_eq!(services.len(), 3, "{plan}");
    assert_eq!(services[0]["service"], "MySQL", "{plan}");
    assert_eq!(services[0]["action"], "create", "{plan}");
    assert_eq!(services[0]["instance"], "mysql-8.4", "{plan}");
    assert!(
        services[0]["version"].as_str().unwrap().starts_with("8.4."),
        "{plan}"
    );
    assert_eq!(services[0]["database"], "shop_db", "{plan}");
    assert_eq!(
        services[0]["from"],
        ".env.example DB_CONNECTION=mysql, docker-compose.yml image mysql/mysql-server:8.4",
        "{plan}"
    );
    assert_eq!(services[1]["service"], "Redis", "{plan}");
    assert_eq!(
        services[1]["from"], ".env.example CACHE_STORE=redis",
        "{plan}"
    );
    assert_eq!(services[2]["service"], "Mailpit", "{plan}");
    assert_eq!(
        services[2]["from"], ".env.example MAIL_MAILER=smtp",
        "{plan}"
    );
    assert_eq!(services[2]["action"], "start", "{plan}");
    assert_eq!(plan["start_with"]["from"], ".env.example", "{plan}");
    assert_eq!(plan["start_with"]["value"][0], "mysql-8.4", "{plan}");
    assert_eq!(
        plan["not_provided"][0], "Elasticsearch (docker-compose.yml image elasticsearch:8.11.0)",
        "{plan}"
    );
    assert!(plan["questions"].as_array().unwrap().is_empty(), "{plan}");
    // A service PenDevo does not provide is a warning only: the create would go on.
    assert!(
        plan["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning
                .as_str()
                .unwrap()
                .starts_with("Not provided by PenDevo: Elasticsearch")),
        "{plan}"
    );
    let env = &plan["env"];
    assert_eq!(env["from_example"], true, "{plan}");
    assert_eq!(env["written"], false, "{plan}");
    assert!(
        env["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|key| key == "MAIL_PORT"),
        "{plan}"
    );
    assert!(!folder.join(".env").exists(), "a dry run writes nothing");
    assert!(
        plan["next"][0].as_str().unwrap().ends_with("--write-env"),
        "{plan}"
    );

    // The text names each choice with where it came from.
    let text = engine.run_in("create --dry-run", folder.clone());
    assert_eq!(text.code, exit::OK, "{}{}", text.out, text.err);
    assert!(
        text.out.contains("(composer.json require ^8.2, download"),
        "{}",
        text.out
    );
    assert!(
        text.out.contains("Not provided by PenDevo: Elasticsearch"),
        "{}",
        text.out
    );
    assert!(text.out.contains("MySQL 8.4."), "{}", text.out);

    // A typed version wins over the repo.
    let ran = engine.run_in("create --dry-run --php 8.3 --json", folder);
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["result"]["builds"][0]["from"], "--php");
}

#[test]
fn several_fitting_instances_are_a_question_and_a_create_waits_for_the_answer() {
    let instances = serde_json::json!([
        { "name": "mysql-a", "engine": "mysql", "version": "8.4.7", "port": 13306 },
        { "name": "mysql-b", "engine": "mysql", "version": "8.4.9", "port": 13307 },
        { "name": "mysql-old", "engine": "mysql", "version": "8.0.40", "port": 13308 },
        { "name": "redis-8", "engine": "redis", "version": "8.10.2", "port": 16379 }
    ]);
    let engine = start_with("create-ask", instances, &[]);
    let folder = fixture(&engine, "shop-ask", &LARAVEL_REPO);
    let ran = engine.run_in("create --dry-run --json", folder.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let plan = ran.json()["result"].clone();
    let question = plan["questions"][0].as_str().unwrap();
    assert!(question.contains("mysql-a, mysql-b"), "{plan}");
    assert!(!question.contains("mysql-old"), "{plan}");
    assert_eq!(plan["services"][0]["action"], "ask", "{plan}");
    // The one Redis fits: it is reused.
    assert_eq!(plan["services"][1]["action"], "reuse", "{plan}");
    assert_eq!(plan["services"][1]["instance"], "redis-8", "{plan}");

    let ran = engine.run_in("create --json", folder.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["error"]["kind"], "refused", "{document}");
    assert!(
        document["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--start-with"),
        "{document}"
    );

    // Named with --start-with, the database goes on that instance.
    let ran = engine.run_in(
        "create --dry-run --start-with mysql-b,redis-8 --json",
        folder,
    );
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let plan = ran.json()["result"].clone();
    assert!(plan["questions"].as_array().unwrap().is_empty(), "{plan}");
    assert_eq!(plan["services"][0]["instance"], "mysql-b", "{plan}");
    assert_eq!(plan["services"][0]["database"], "shop_db", "{plan}");
    assert_eq!(plan["start_with"]["from"], "--start-with", "{plan}");
}

#[test]
fn create_dry_run_reads_a_next_repo_and_db_create_write_env_needs_a_project() {
    let engine = start("create-next");
    let folder = fixture(
        &engine,
        "next-repo",
        &[
            (".nvmrc", "22\n"),
            (
                "package.json",
                r#"{"scripts":{"dev":"next dev"},"dependencies":{"next":"15"},"packageManager":"pnpm@9.15.0"}"#,
            ),
            (".env.example", "DB_CONNECTION=sqlite\n"),
        ],
    );
    let ran = engine.run_in("create --dry-run --json", folder);
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let plan = ran.json()["result"].clone();
    assert_eq!(plan["runtime"]["value"], "node", "{plan}");
    assert_eq!(plan["builds"][0]["from"], ".nvmrc 22", "{plan}");
    assert!(
        plan["builds"][0]["version"]
            .as_str()
            .unwrap()
            .starts_with("22."),
        "{plan}"
    );
    assert_eq!(plan["package_manager"]["value"], "pnpm", "{plan}");
    assert!(plan["services"].as_array().unwrap().is_empty(), "{plan}");
    assert!(
        plan["notes"][0].as_str().unwrap().starts_with("SQLite"),
        "{plan}"
    );
    assert!(
        plan["processes"]["value"][0]
            .as_str()
            .unwrap()
            .contains("pnpm dev"),
        "{plan}"
    );

    // --write-env goes with a project folder.
    let outside = engine.run_in(
        "db create blog --instance mysql-8.4 --write-env --json",
        engine.root.clone(),
    );
    assert_eq!(
        outside.code,
        exit::NOT_FOUND,
        "{}{}",
        outside.out,
        outside.err
    );
    assert!(
        outside.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--write-env"),
        "{}",
        outside.out
    );
}

#[test]
fn create_dry_run_reads_php_node_and_static_folders() {
    let engine = start("create-plan");
    let php = fixture(&engine, "blog", &[("index.php", "<?php echo 1;")]);
    let ran = engine.run_in("create --dry-run --json", php.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let plan = &ran.json()["result"];
    assert_eq!(plan["created"], false);
    assert_eq!(plan["name"]["value"], "blog");
    assert_eq!(plan["folder_kind"], "php");
    assert_eq!(plan["template"]["value"], "existing");
    assert!(engine.root.join("data").join("projects").read_dir().is_ok());
    let text = engine.run_in("create --dry-run --web-server nginx", php);
    assert_eq!(text.code, exit::OK, "{}{}", text.out, text.err);
    assert!(text.out.contains("Dry run"), "{}", text.out);
    assert!(text.out.contains("(--web-server, download"), "{}", text.out);
    assert!(
        text.out.contains("Dry run: nothing was created."),
        "{}",
        text.out
    );

    let node = fixture(
        &engine,
        "web",
        &[(
            "package.json",
            r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"^7"}}"#,
        )],
    );
    let ran = engine.run_in("create --dry-run --json", node);
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["result"]["folder_kind"], "node");

    let site = fixture(&engine, "site", &[("index.html", "<h1>hi</h1>")]);
    let ran = engine.run_in("create --dry-run --json", site);
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["result"]["folder_kind"], "static");

    let list = engine.run_in("create --list", engine.root.clone());
    assert_eq!(list.code, exit::OK, "{}{}", list.out, list.err);
    assert!(list.out.contains("laravel"), "{}", list.out);
    assert!(list.out.contains("Projects folder"), "{}", list.out);

    // The project's own folder is a project already.
    let taken = engine.run_in("create --dry-run", engine.shop());
    assert_eq!(taken.code, exit::FAILED, "{}{}", taken.out, taken.err);
}

#[test]
fn create_refuses_foreign_folders_and_a_node_app_without_a_script() {
    let engine = start("create-refuse");
    let python = fixture(&engine, "py", &[("requirements.txt", "flask\n")]);
    let ran = engine.run_in("create --dry-run", python);
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("Python"), "{}", ran.err);

    let bare = fixture(&engine, "bare", &[("package.json", r#"{"name":"bare"}"#)]);
    let ran = engine.run_in("create --dry-run", bare.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("--command"), "{}", ran.err);
    let ran = engine.run_in("create --dry-run --command node --json", bare);
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
}

/// Roadmap 43.6: `pendevo live` prints the setting, turns it on and off through the save, and
/// `describe` and `config` show the same `live_reload` and `live_skip_paths` (design updates
/// BX 12: a Blank project has none).
#[test]
fn live_prints_and_switches_live_reload_and_describe_and_config_agree() {
    let engine = start("live");
    let off = engine.run_in("live", engine.shop());
    assert_eq!(off.code, exit::OK, "{}{}", off.out, off.err);
    assert_eq!(
        off.out,
        "Live reload is off for shop.\nNo live reload on: none\n"
    );

    let on = engine.run_in("live on --json", engine.shop());
    assert_eq!(on.code, exit::OK, "{}{}", on.out, on.err);
    let result = on.json()["result"].clone();
    assert_eq!(result["name"], "shop");
    assert_eq!(result["live_reload"], true);
    assert_eq!(result["live_skip_paths"], serde_json::json!([]));
    assert_eq!(result["state"], "waiting");
    assert_eq!(result["connected"], 0);
    assert_eq!(result["hints"], serde_json::json!([]));
    assert_eq!(
        result["message"],
        "Turned live reload on. Live reload is on for shop: it starts when shop runs."
    );
    // The same setting, read by the other commands (and saved: the file says so too).
    let details = engine.run_in("describe shop --json", engine.root.clone());
    assert_eq!(details.json()["result"]["live_reload"], true);
    assert_eq!(
        details.json()["result"]["live_skip_paths"],
        serde_json::json!([])
    );
    let config = engine.run_in("config shop --json", engine.root.clone());
    assert_eq!(config.json()["result"]["live_reload"], true);
    assert_eq!(
        config.json()["result"]["live_skip_paths"],
        serde_json::json!([])
    );
    let text = engine.run_in("config shop", engine.root.clone());
    assert!(text.out.contains("Live reload     on"), "{}", text.out);
    assert!(text.out.contains("No live reload  none"), "{}", text.out);
    let text = engine.run_in("describe shop", engine.root.clone());
    assert!(text.out.contains("Live reload     on"), "{}", text.out);
    assert!(text.out.contains("No live reload  none"), "{}", text.out);

    let again = engine.run_in("live on shop", engine.root.clone());
    assert_eq!(again.code, exit::OK, "{}{}", again.out, again.err);
    assert!(
        again
            .out
            .starts_with("Nothing changed: live reload was on already."),
        "{}",
        again.out
    );

    let off = engine.run_in("live off shop", engine.root.clone());
    assert_eq!(off.code, exit::OK, "{}{}", off.out, off.err);
    assert_eq!(
        off.out,
        "Turned live reload off. Live reload is off for shop.\nNo live reload on: none\n"
    );
    let config = engine.run_in("config shop --json", engine.root.clone());
    assert_eq!(config.json()["result"]["live_reload"], false);

    let missing = engine.run_in("live on nope --json", engine.root.clone());
    assert_eq!(
        missing.code,
        exit::NOT_FOUND,
        "{}{}",
        missing.out,
        missing.err
    );
}

#[test]
fn config_prints_changes_and_refuses_unknown_versions() {
    let engine = start("config");
    let ran = engine.run_in("config", engine.shop());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert!(ran.out.starts_with("Project"), "{}", ran.out);
    assert!(ran.out.contains("shop.localhost"), "{}", ran.out);

    let ran = engine.run_in("config shop --start-on-open on --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["result"]["start_on_open"], true);
    let again = engine.run_in("config shop --json", engine.root.clone());
    assert_eq!(again.json()["result"]["start_on_open"], true);
    assert_eq!(again.json()["result"]["url_rewriting"], "auto");

    // Roadmap 37.7: the URL rewriting is set as the other settings, and describe shows it.
    let ran = engine.run_in(
        "config shop --url-rewriting front-controller --json",
        engine.root.clone(),
    );
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let result = &ran.json()["result"];
    assert_eq!(result["url_rewriting"], "front-controller");
    assert_eq!(
        result["changed"][0],
        "Proxy \u{203a} URL rewriting: Auto \u{2192} Send to index.php"
    );
    let details = engine.run_in("describe shop --json", engine.root.clone());
    assert_eq!(
        details.json()["result"]["url_rewriting"],
        serde_json::json!({
            "setting": "front-controller",
            "mode": "front-controller",
            "reason": "set for this project"
        })
    );
    let ran = engine.run_in("config shop --url-rewriting sometimes", engine.root.clone());
    assert_eq!(ran.code, exit::USAGE, "{}{}", ran.out, ran.err);

    // PHP 99.1 is not listed, so windows.php.net is checked first; the test engine is offline.
    let ran = engine.run_in("config shop --php 99.1 --json", engine.root.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["error"]["kind"], "offline", "{document}");
    // The error keeps its shape: only the message says the next steps.
    let keys: Vec<&String> = document["error"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["kind", "message"], "{document}");
    let message = document["error"]["message"].as_str().unwrap();
    assert!(message.contains("99.1"), "{message}");
    let installed = message.find("(1) ").expect(message);
    let update = message
        .find("(2) run pendevo update --check")
        .expect(message);
    let by_hand = message
        .find("(3) only after asking the user")
        .expect(message);
    let rescan = message.find("pendevo components rescan").expect(message);
    assert!(
        installed < update && update < by_hand && by_hand < rescan,
        "{message}"
    );
}

#[test]
fn share_needs_yes_a_running_project_and_stop_is_harmless() {
    let engine = start("share");
    // Without --yes nothing is shared: exit 2 and why.
    let ran = engine.run_in("share --json", engine.shop());
    assert_eq!(ran.code, exit::USAGE, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["error"]["kind"], "usage", "{document}");
    let message = document["error"]["message"].as_str().unwrap();
    assert!(message.contains("open to anyone"), "{message}");
    assert!(
        message.contains("--yes only when the user asked"),
        "{message}"
    );

    // A project that is not running is refused with what to do next.
    let ran = engine.run_in("share --yes --json", engine.shop());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["command"], "share", "{document}");
    assert_eq!(document["error"]["kind"], "refused", "{document}");
    let message = document["error"]["message"].as_str().unwrap();
    assert!(message.contains("`pendevo start shop`"), "{message}");

    // An unknown project is not found.
    let ran = engine.run_in("share nope --yes --json", engine.root.clone());
    assert_eq!(ran.code, exit::NOT_FOUND, "{}{}", ran.out, ran.err);

    // Stopping a share that does not exist needs no --yes and changes nothing.
    let ran = engine.run_in("share --stop shop --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["command"], "share --stop", "{document}");
    assert_eq!(document["result"]["was_shared"], false, "{document}");

    // The list has no public address while nothing is shared.
    let ran = engine.run_in("list --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(
        ran.json()["result"]["projects"][0]["share_url"],
        Value::Null
    );
}

#[test]
fn delete_needs_yes_and_moves_a_parked_folder_to_the_recycle_bin() {
    let engine = start("delete");
    let ran = engine.run_in("delete shop", engine.root.clone());
    assert_eq!(ran.code, exit::USAGE, "{}{}", ran.out, ran.err);

    // shop is in the projects folder, which is parked: the Recycle Bin refuses first, so
    // nothing is deleted and the error names the permanent delete.
    engine.bin.refuse.store(true, Ordering::SeqCst);
    let ran = engine.run_in("delete shop --yes --json", engine.root.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(
        document["error"]["kind"], "recycle_bin_refused",
        "{document}"
    );
    let message = document["error"]["message"].as_str().unwrap();
    assert!(message.contains("Nothing was deleted"), "{message}");
    assert!(
        message.contains("pendevo delete shop --permanent --yes"),
        "{message}"
    );
    assert!(engine.shop().is_dir());

    // Moved to the Recycle Bin.
    engine.bin.refuse.store(false, Ordering::SeqCst);
    let ran = engine.run_in("delete shop --yes --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let result = &ran.json()["result"];
    assert_eq!(result["project"], "shop");
    assert_eq!(result["code_folder"], "recycle_bin");
    assert_eq!(result["folder"], engine.shop().to_string_lossy().as_ref());
    assert_eq!(result["linked_databases"], serde_json::json!([]));
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("Its code folder is in the Recycle Bin"),
        "{result}"
    );
    assert!(!engine.shop().exists());
    assert!(engine.root.join("recycle-bin").join("shop").is_dir());
    let list = engine.run_in("list --json", engine.root.clone());
    assert_eq!(list.json()["result"]["projects"], serde_json::json!([]));
}

#[test]
fn delete_keeps_a_folder_outside_parked_folders_and_permanent_needs_a_parked_one() {
    let engine = start("delete-kept");
    let ran = engine.run_in("unpark www", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let ran = engine.run_in("delete shop --permanent --yes --json", engine.root.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["error"]["kind"], "refused");
    assert!(engine.shop().is_dir());

    let ran = engine.run_in("delete shop --yes", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(
        ran.out,
        "shop deleted. Its code folder and databases were kept.\n"
    );
    assert!(engine.shop().is_dir());
    assert!(!engine.root.join("recycle-bin").exists());
}

#[test]
fn a_permanent_delete_removes_a_parked_folder_for_good() {
    let engine = start("delete-permanent");
    // Before the Recycle Bin refused, --permanent is refused, as in the app (roadmap 41.5).
    let ran = engine.run_in("delete --permanent --yes --json", engine.shop());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["error"]["kind"], "refused");
    assert!(engine.shop().is_dir());

    engine.bin.refuse.store(true, Ordering::SeqCst);
    let ran = engine.run_in("delete --yes --json", engine.shop());
    assert_eq!(ran.json()["error"]["kind"], "recycle_bin_refused");
    let message = ran.json()["error"]["message"].as_str().unwrap().to_owned();
    assert!(message.contains("can now be deleted for good"), "{message}");
    assert!(engine.shop().is_dir());

    let ran = engine.run_in("delete --permanent --yes --json", engine.shop());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["result"]["code_folder"], "deleted");
    assert!(!engine.shop().exists());
    assert!(!engine.root.join("recycle-bin").exists());
}

#[test]
fn components_list_rescan_and_an_offline_refresh() {
    let engine = start("components");
    let ran = engine.run_in("components list php --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["command"], "components list");
    assert_eq!(document["result"]["components"][0]["kind"], "php");
    assert!(
        document["result"]["components"][0]["installed"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let ran = engine.run_in("components list", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("Node.js (node)"), "{}", ran.out);

    let ran = engine.run_in("components rescan", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);

    let ran = engine.run_in("components refresh nginx", engine.root.clone());
    assert_eq!(ran.code, exit::USAGE, "{}{}", ran.out, ran.err);

    // The test engine is offline: the source fails, and the command says so.
    let ran = engine.run_in("components refresh node", engine.root.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    assert!(ran.out.starts_with("Node.js"), "{}", ran.out);
    assert!(ran.out.contains("failed: "), "{}", ran.out);
    assert!(ran.out.contains("Checked 1 source in"), "{}", ran.out);
    let ran = engine.run_in("components refresh node --json", engine.root.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["error"]["kind"], "offline", "{document}");
    assert_eq!(document["result"]["failed"], 1, "{document}");
    assert_eq!(document["result"]["sources"][0]["status"], "failed");
    assert_eq!(document["result"]["sources"][0]["error"]["kind"], "offline");

    let ran = engine.run_in("components install node 99 --json", engine.root.clone());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["error"]["kind"], "offline", "{document}");
}

#[test]
fn parked_park_and_unpark_with_text_and_json() {
    let engine = start("parked");
    let www = engine.root.join("www");
    // The projects folder is parked by default, and shop's folder is in it.
    let ran = engine.run_in("parked --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["command"], "parked");
    let folders = document["result"]["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0]["folder"], www.to_string_lossy().as_ref());
    assert_eq!(folders[0]["projects_folder"], true);
    assert_eq!(
        folders[0]["projects"],
        serde_json::json!([{ "name": "shop", "new": false, "naming": null }])
    );
    let ran = engine.run_in("describe shop --json", engine.root.clone());
    let parked = &ran.json()["result"]["parked"];
    assert_eq!(parked["folder"], www.to_string_lossy().as_ref());
    assert_eq!(parked["found"], false, "shop was made by the owner");

    // A folder of sites, parked by a path from the current folder.
    let sites = engine.root.join("sites");
    std::fs::create_dir_all(sites.join("blog")).unwrap();
    std::fs::write(sites.join("blog").join("index.html"), "<h1>blog</h1>").unwrap();
    // A second "shop": the name is taken, so it gets a number.
    std::fs::create_dir_all(sites.join("shop")).unwrap();
    std::fs::write(sites.join("shop").join("index.html"), "<h1>shop</h1>").unwrap();
    let ran = engine.run_in("park sites --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    let document = ran.json();
    assert_eq!(document["command"], "park");
    assert_eq!(document["result"]["changed"], true);
    let folders = document["result"]["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 2);
    assert_eq!(folders[1]["folder"], sites.to_string_lossy().as_ref());
    assert_eq!(
        folders[1]["projects"],
        serde_json::json!([
            { "name": "blog", "new": true, "naming": null },
            {
                "name": "shop-2",
                "new": true,
                "naming": format!("Named shop-2: shop is used by {}", engine.shop().display())
            }
        ])
    );
    let ran = engine.run_in("describe blog", engine.root.clone());
    assert!(
        ran.out
            .contains("added by PenDevo from the folder (new); never changed"),
        "{}",
        ran.out
    );
    let ran = engine.run_in("describe shop-2 --json", engine.root.clone());
    let parked = &ran.json()["result"]["parked"];
    assert_eq!(
        parked["naming"],
        format!("Named shop-2: shop is used by {}", engine.shop().display()).as_str()
    );

    // Parked already: nothing changes. The text lists each folder.
    let ran = engine.run_in("park", sites);
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("is parked already"), "{}", ran.out);
    assert!(
        ran.out.contains(&format!(
            "  Projects: blog (new), shop-2 (new)\n  Named shop-2: shop is used by {}\n",
            engine.shop().display()
        )),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("(projects folder)"), "{}", ran.out);

    // Unparked: the folder goes, its project stays.
    let ran = engine.run_in("unpark sites --json", engine.root.clone());
    assert_eq!(ran.code, exit::OK, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["result"]["changed"], true);
    assert_eq!(
        ran.json()["result"]["folders"].as_array().map(Vec::len),
        Some(1)
    );
    let list = engine.run_in("list --json", engine.root.clone());
    let names: Vec<String> = list.json()["result"]["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|project| project["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(names.contains(&"blog".to_owned()), "{names:?}");
    let ran = engine.run_in("unpark sites --json", engine.root.clone());
    assert_eq!(ran.code, exit::NOT_FOUND, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["error"]["kind"], "not_found");

    // Folders whose subfolders are not projects are refused.
    let ran = engine.run_in("park --json", engine.shop());
    assert_eq!(ran.code, exit::FAILED, "{}{}", ran.out, ran.err);
    assert!(
        ran.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("project shop"),
        "{}",
        ran.out
    );
    let ran = engine.run_in("park missing", engine.root.clone());
    assert_eq!(ran.code, exit::NOT_FOUND, "{}{}", ran.out, ran.err);
    let ran = engine.run_in("parked shop", engine.root.clone());
    assert_eq!(ran.code, exit::USAGE, "{}{}", ran.out, ran.err);
}

/// A pipe of another Windows account (here one only SYSTEM may open): the command sends
/// nothing, says so, and does not try to open PenDevo (design updates BI.1).
#[test]
fn a_pipe_of_another_account_is_refused_and_pendevo_is_not_opened() {
    let pipe = format!(r"\\.\pipe\PenDevo-test-cli-foreign-{}", std::process::id());
    let _listener =
        pendevo_core::platform::windows::listen_pipe_only_for(&pipe, "S-1-5-18").unwrap();
    let setup = Setup {
        pipe: Ok(pipe),
        folder: None,
        // An exe with no pendevo.exe next to it: opening the app would say so instead.
        command_exe: Some(
            std::env::temp_dir()
                .join("no-app-here")
                .join("pendevo-cli.exe"),
        ),
        ready_wait: Duration::from_secs(1),
        app_paths: None,
    };
    let list = run_with("list", &setup);
    assert_eq!(list.code, exit::UNREACHABLE);
    assert!(
        list.err.contains(
            "Another Windows account (an unknown account) serves the pipe the pendevo command uses, not your PenDevo. Nothing was sent."
        ),
        "{}",
        list.err
    );
    assert!(
        !list.err.contains("cannot find pendevo.exe"),
        "{}",
        list.err
    );
    let list = run_with("list --json", &setup);
    assert_eq!(list.code, exit::UNREACHABLE);
    let message = list.json()["error"]["message"].as_str().unwrap().to_owned();
    assert!(
        message.contains("Sign that account out or restart Windows"),
        "{message}"
    );
}
