//! Tests of the project check: one fixture folder per problem and per clean template.

use std::path::{Path, PathBuf};

use super::*;
use crate::project::{JsEngine, JsRuntime, Template};
use crate::templates::default_commands;

/// A project folder made for one test, removed when the test ends.
struct Fixture {
    folder: PathBuf,
}

impl Fixture {
    /// Makes a fresh folder with files. A name ending in `/` makes an empty folder.
    ///
    /// * `name` - the test's name, unique among the tests.
    /// * `files` - the files and their content.
    fn new(name: &str, files: &[(&str, &str)]) -> Fixture {
        let folder =
            std::env::temp_dir().join(format!("pendevo-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let fixture = Fixture { folder };
        for (file, content) in files {
            fixture.write(file, content);
        }
        fixture
    }

    /// Writes a file, or makes a folder for a name ending in `/`.
    fn write(&self, file: &str, content: &str) {
        let path = self.folder.join(file.trim_end_matches('/'));
        if file.ends_with('/') {
            std::fs::create_dir_all(path).unwrap();
            return;
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// Removes a file or folder.
    fn remove(&self, file: &str) {
        let path = self.folder.join(file.trim_end_matches('/'));
        if path.is_dir() {
            std::fs::remove_dir_all(path).unwrap();
        } else {
            std::fs::remove_file(path).unwrap();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A PHP project of a template in a folder, with the template's commands and web root.
fn php_project(template: Template, folder: &Path) -> Project {
    let mut project = crate::project::tests::php_project("shop", 8081, 9101);
    project.template = template;
    project.folder = folder.to_path_buf();
    let (commands, web_root) = default_commands(template, &project.runtime, folder);
    project.commands = commands;
    project.web_root = web_root;
    project
}

/// A Node.js or Bun project of a template in a folder, with the template's commands.
fn js_project(template: Template, engine: JsEngine, folder: &Path) -> Project {
    let mut project = php_project(Template::Blank, folder);
    project.template = template;
    project.runtime = Runtime::Js(JsRuntime {
        engine,
        version: "node-a1b2c3d4".to_owned(),
        app_port: Port(41234),
    });
    let (commands, web_root) = default_commands(template, &project.runtime, folder);
    project.commands = commands;
    project.web_root = web_root;
    project
}

/// A MySQL instance on a port; `lists` makes it a running one.
fn mysql(name: &str, port: u16, lists: Option<(&[&str], &[&str])>) -> InstanceFacts {
    InstanceFacts {
        name: name.to_owned(),
        engine: Engine::Mysql,
        port: Port(port),
        lists: lists.map(|(databases, users)| InstanceLists {
            databases: databases.iter().map(|name| (*name).to_owned()).collect(),
            users: Some(users.iter().map(|name| (*name).to_owned()).collect()),
        }),
    }
}

/// Inputs with PHP 8.4.15, Node.js 24.11.1 and a running `mysql-8.4` on 3306 that has the
/// databases `shop`, `wp` and `joomla` and the users `root` and `pendevo_admin`.
fn inputs() -> CheckInputs {
    CheckInputs {
        php_version: Some("8.4.15".to_owned()),
        node_version: Some("24.11.1".to_owned()),
        instances: vec![mysql(
            "mysql-8.4",
            3306,
            Some((&["shop", "wp", "joomla"], &["root", "pendevo_admin"])),
        )],
    }
}

/// Returns the codes of a check, in order.
fn codes(problems: &[Problem]) -> Vec<&'static str> {
    problems
        .iter()
        .map(|problem| problem.code.as_str())
        .collect()
}

/// Returns the one problem of a code.
fn find(problems: &[Problem], code: ProblemCode) -> &Problem {
    problems
        .iter()
        .find(|problem| problem.code == code)
        .unwrap_or_else(|| panic!("no {code:?} in {problems:#?}"))
}

const LARAVEL_ENV: &str = "APP_NAME=Shop\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\n\
                           DB_PORT=3306\nDB_DATABASE=shop\nDB_USERNAME=root\nDB_PASSWORD=\n";

/// A Laravel folder as `composer create-project` leaves it.
fn laravel(name: &str) -> Fixture {
    Fixture::new(
        name,
        &[
            (
                "composer.json",
                r#"{"require":{"php":"^8.2","laravel/framework":"^12.0"}}"#,
            ),
            ("artisan", "#!/usr/bin/env php"),
            ("public/index.php", "<?php"),
            ("vendor/autoload.php", "<?php"),
            (".env", LARAVEL_ENV),
            (".env.example", LARAVEL_ENV),
            (
                "package.json",
                r#"{"scripts":{"dev":"vite","build":"vite build"},"devDependencies":{"vite":"^7.0.0"}}"#,
            ),
            ("package-lock.json", "{}"),
            ("node_modules/", ""),
        ],
    )
}

/// A WordPress folder after its installer ran.
fn wordpress(name: &str) -> Fixture {
    Fixture::new(
        name,
        &[
            ("index.php", "<?php"),
            ("wp-load.php", "<?php"),
            ("wp-includes/version.php", "<?php"),
            (
                "wp-config.php",
                "<?php\ndefine( 'DB_NAME', 'wp' );\ndefine( 'DB_USER', 'root' );\n\
                 define( 'DB_PASSWORD', '' );\ndefine( 'DB_HOST', 'localhost' );\n",
            ),
        ],
    )
}

/// A Joomla folder after its installer ran.
fn joomla(name: &str) -> Fixture {
    Fixture::new(
        name,
        &[
            ("index.php", "<?php"),
            ("administrator/index.php", "<?php"),
            ("libraries/src/Factory.php", "<?php"),
            (
                "configuration.php",
                "<?php\nclass JConfig {\n\tpublic $dbtype = 'mysqli';\n\tpublic $host = \
                 '127.0.0.1';\n\tpublic $user = 'root';\n\tpublic $db = 'joomla';\n}\n",
            ),
        ],
    )
}

/// A Next.js folder as `create-next-app` leaves it.
fn next(name: &str) -> Fixture {
    Fixture::new(
        name,
        &[
            (
                "package.json",
                r#"{"scripts":{"dev":"next dev","build":"next build"},"dependencies":{"next":"16.0.0","react":"19"},"engines":{"node":">=20.9.0"}}"#,
            ),
            ("package-lock.json", "{}"),
            ("node_modules/", ""),
        ],
    )
}

// Clean templates: no problems.

#[test]
fn a_clean_laravel_has_no_problems() {
    let fixture = laravel("clean-laravel");
    let project = php_project(Template::Laravel, &fixture.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_clean_wordpress_has_no_problems() {
    let fixture = wordpress("clean-wordpress");
    let project = php_project(Template::WordPress, &fixture.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_clean_joomla_has_no_problems() {
    let fixture = joomla("clean-joomla");
    let project = php_project(Template::Joomla, &fixture.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_clean_next_has_no_problems() {
    let fixture = next("clean-next");
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_clean_nuxt_has_no_problems() {
    let fixture = Fixture::new(
        "clean-nuxt",
        &[
            (
                "package.json",
                r#"{"scripts":{"dev":"nuxt dev"},"dependencies":{"nuxt":"^4.0.0","vue":"^3.5.0"}}"#,
            ),
            ("package-lock.json", "{}"),
            ("node_modules/", ""),
        ],
    );
    let project = js_project(Template::Nuxt, JsEngine::Node, &fixture.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_clean_vite_on_bun_has_no_problems() {
    let fixture = Fixture::new(
        "clean-vite",
        &[
            (
                "package.json",
                r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"^7.0.0"}}"#,
            ),
            ("bun.lock", ""),
            ("node_modules/", ""),
        ],
    );
    let project = js_project(Template::Vite, JsEngine::Bun, &fixture.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn clean_blank_projects_have_no_problems() {
    let php = Fixture::new("clean-blank-php", &[("index.php", "<?php")]);
    let project = php_project(Template::Blank, &php.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
    // A Blank Node.js project starts as an empty folder with no package.json.
    let node = Fixture::new("clean-blank-node", &[]);
    let project = js_project(Template::Blank, JsEngine::Node, &node.folder);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
    node.write("server.js", "require('http')");
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_clean_existing_express_folder_has_no_problems() {
    let fixture = Fixture::new(
        "clean-express",
        &[
            (
                "package.json",
                r#"{"scripts":{"start":"node server.js"},"dependencies":{"express":"5"}}"#,
            ),
            ("pnpm-lock.yaml", ""),
            ("node_modules/", ""),
        ],
    );
    let project = js_project(Template::Existing, JsEngine::Node, &fixture.folder);
    assert_eq!(project.commands.processes[0].command, "pnpm start");
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

// Every project.

#[test]
fn a_folder_that_is_gone_or_empty_is_told_alone() {
    let fixture = Fixture::new("gone", &[]);
    let project = php_project(Template::Laravel, &fixture.folder.join("moved"));
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["folder_missing"]);
    assert_eq!(problems[0].text, "The project folder is gone");
    assert_eq!(problems[0].found, project.folder.display().to_string());
    let project = php_project(Template::Existing, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["folder_empty"]);
    assert_eq!(problems[0].text, "The project folder is empty");
}

#[test]
fn a_laravel_folder_that_now_holds_wordpress_looks_like_other() {
    let fixture = wordpress("laravel-wordpress");
    let project = php_project(Template::Laravel, &fixture.folder);
    let problems = check_project(&project, &inputs());
    let problem = find(&problems, ProblemCode::LooksLikeOther);
    assert_eq!(
        problem.text,
        "Created as Laravel, but the folder now looks like WordPress"
    );
    assert_eq!(problem.found, "wp-includes/, wp-config.php, wp-load.php");
    // Laravel's web root public/ is gone too; the config read is WordPress's, which fits.
    assert_eq!(codes(&problems), ["looks_like_other", "web_root_missing"]);
}

#[test]
fn a_joomla_folder_that_now_holds_next_is_only_told_so() {
    let fixture = next("joomla-next");
    let project = php_project(Template::Joomla, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["looks_like_other"]);
    assert_eq!(
        problems[0].text,
        "Created as Joomla, but the folder now looks like Next.js"
    );
    assert_eq!(problems[0].found, "package.json has next");
}

#[test]
fn blank_and_existing_projects_are_only_checked_against_their_runtime() {
    let fixture = next("blank-php-next");
    let project = php_project(Template::Blank, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["looks_like_other"]);
    assert_eq!(
        problems[0].text,
        "Created as a PHP project, but the folder now looks like a Node.js project"
    );
    // A static page served by PHP with a package.json for its CSS build is still PHP.
    fixture.write("index.html", "<html>");
    assert_eq!(check_project(&project, &inputs()), Vec::new());

    let fixture = Fixture::new(
        "existing-node-php",
        &[("composer.json", "{}"), ("index.php", "<?php")],
    );
    let project = js_project(Template::Existing, JsEngine::Node, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["looks_like_other"]);
    assert_eq!(
        problems[0].text,
        "Created as a Node.js project, but the folder now looks like a PHP project"
    );
    assert_eq!(
        problems[0].found,
        "composer.json, index.php; no package.json"
    );
}

// PHP projects.

#[test]
fn a_missing_web_root_or_index_is_told() {
    let fixture = laravel("web-root");
    let project = php_project(Template::Laravel, &fixture.folder);
    fixture.remove("public/index.php");
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["index_missing"]);
    assert_eq!(problems[0].found, "no index.php or index.html in public/");
    fixture.remove("public/");
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["web_root_missing"]);
    assert_eq!(problems[0].text, "The web root public/ is gone");
}

#[test]
fn a_php_that_does_not_fit_composer_json_is_told() {
    let fixture = laravel("php-version");
    let project = php_project(Template::Laravel, &fixture.folder);
    let mut old_php = inputs();
    old_php.php_version = Some("8.1.31".to_owned());
    let problems = check_project(&project, &old_php);
    let problem = find(&problems, ProblemCode::PhpVersion);
    assert_eq!(problem.text, "PHP 8.1.31 does not fit composer.json");
    assert_eq!(problem.found, "require.php ^8.2");
    assert_eq!(
        problem.hint.as_deref(),
        Some("Pick a PHP that fits in Project settings")
    );
    // config.platform.php pins the line the dependencies were picked for.
    fixture.write(
        "composer.json",
        r#"{"require":{"php":"^8.2","laravel/framework":"^12.0"},"config":{"platform":{"php":"8.3.0"}}}"#,
    );
    let problems = check_project(&project, &inputs());
    assert_eq!(
        find(&problems, ProblemCode::PhpVersion).found,
        "config.platform.php 8.3.0"
    );
    let mut fits = inputs();
    fits.php_version = Some("8.3.30".to_owned());
    assert_eq!(check_project(&project, &fits), Vec::new());
    // A version PenDevo cannot read is skipped.
    fits.php_version = Some("php-a1b2c3d4".to_owned());
    assert_eq!(check_project(&project, &fits), Vec::new());
}

#[test]
fn a_missing_config_file_is_told() {
    let fixture = laravel("env-missing");
    let project = php_project(Template::Laravel, &fixture.folder);
    fixture.remove(".env");
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["config_missing"]);
    assert_eq!(problems[0].text, ".env is missing");
    assert_eq!(problems[0].found, ".env.example is there, .env is not");

    let fixture = joomla("joomla-config-missing");
    let project = php_project(Template::Joomla, &fixture.folder);
    fixture.remove("configuration.php");
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["config_missing"]);
    assert_eq!(problems[0].text, "configuration.php is missing");
    // A Joomla whose installer has not run yet has installation/.
    fixture.write("installation/index.php", "<?php");
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

#[test]
fn a_wordpress_not_set_up_yet_is_a_note() {
    let fixture = wordpress("wordpress-new");
    fixture.remove("wp-config.php");
    fixture.write("wp-config-sample.php", "<?php");
    let project = php_project(Template::WordPress, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["config_missing"]);
    assert_eq!(problems[0].severity, Severity::Note);
    assert_eq!(problems[0].found, "wp-config-sample.php only");
}

#[test]
fn a_config_on_a_port_pendevo_does_not_have_is_told() {
    let fixture = laravel("config-port");
    let project = php_project(Template::Laravel, &fixture.folder);
    let mut other_port = inputs();
    other_port.instances = vec![mysql("mysql-8.4", 3307, None)];
    let problems = check_project(&project, &other_port);
    assert_eq!(codes(&problems), ["config_port"]);
    let problem = &problems[0];
    assert_eq!(
        problem.text,
        ".env points at port 3306, where PenDevo has no MySQL or MariaDB instance"
    );
    assert_eq!(
        problem.found,
        "DB_HOST=127.0.0.1, DB_PORT=3306; PenDevo has mysql-8.4 on 3307"
    );
    assert_eq!(
        problem.hint.as_deref(),
        Some("Set DB_PORT=3307 in .env (mysql-8.4)")
    );
    let mut none = inputs();
    none.instances.clear();
    let problems = check_project(&project, &none);
    assert_eq!(
        problems[0].found,
        "DB_HOST=127.0.0.1, DB_PORT=3306; PenDevo has no MySQL or MariaDB instance"
    );
    assert_eq!(
        problems[0].hint.as_deref(),
        Some("Add a MySQL or MariaDB instance in Databases")
    );
    // A database on another computer is not compared.
    fixture.write(".env", &LARAVEL_ENV.replace("127.0.0.1", "db.example.com"));
    assert_eq!(check_project(&project, &none), Vec::new());
    // SQLite needs no instance.
    fixture.write(".env", "DB_CONNECTION=sqlite\n");
    assert_eq!(check_project(&project, &none), Vec::new());
}

#[test]
fn wordpress_and_joomla_hosts_carry_their_port() {
    let fixture = wordpress("wordpress-port");
    fixture.write(
        "wp-config.php",
        "<?php\ndefine('DB_NAME', 'wp');\ndefine('DB_USER', 'root');\n\
         define('DB_HOST', '127.0.0.1:3310');\n",
    );
    let project = php_project(Template::WordPress, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["config_port"]);
    assert_eq!(
        problems[0].found,
        "DB_HOST=127.0.0.1:3310; PenDevo has mysql-8.4 on 3306"
    );
    assert_eq!(
        problems[0].hint.as_deref(),
        Some("Set DB_HOST to 127.0.0.1:3306 in wp-config.php (mysql-8.4)")
    );

    let fixture = joomla("joomla-port");
    fixture.write(
        "configuration.php",
        "<?php\nclass JConfig {\n\tpublic $host = 'localhost:3310';\n\tpublic $db = 'joomla';\n}\n",
    );
    let project = php_project(Template::Joomla, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["config_port"]);
    assert_eq!(
        problems[0].hint.as_deref(),
        Some("Set $host to 127.0.0.1:3306 in configuration.php (mysql-8.4)")
    );
}

#[test]
fn the_database_and_user_are_checked_only_while_the_instance_runs() {
    let fixture = laravel("config-database");
    fixture.write(
        ".env",
        &LARAVEL_ENV
            .replace("DB_DATABASE=shop", "DB_DATABASE=store")
            .replace("DB_USERNAME=root", "DB_USERNAME=store_user"),
    );
    let project = php_project(Template::Laravel, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["config_database", "config_user"]);
    assert_eq!(problems[0].text, "The database store is not on mysql-8.4");
    assert_eq!(
        problems[0].found,
        "DB_DATABASE=store; mysql-8.4 has shop, wp, joomla"
    );
    assert_eq!(
        problems[0].hint.as_deref(),
        Some("Run pendevo db create store --instance mysql-8.4")
    );
    assert_eq!(problems[1].text, "The user store_user is not on mysql-8.4");
    assert_eq!(
        problems[1].found,
        "DB_USERNAME=store_user; mysql-8.4 has root, pendevo_admin"
    );
    let mut stopped = inputs();
    stopped.instances = vec![mysql("mysql-8.4", 3306, None)];
    assert_eq!(check_project(&project, &stopped), Vec::new());
    // Users not read from the server: only the database is compared.
    let mut users_unknown = inputs();
    if let Some(lists) = users_unknown.instances[0].lists.as_mut() {
        lists.users = None;
    }
    assert_eq!(
        codes(&check_project(&project, &users_unknown)),
        ["config_database"]
    );
}

#[test]
fn a_missing_vendor_folder_is_told() {
    let fixture = laravel("vendor");
    fixture.remove("vendor/");
    let project = php_project(Template::Laravel, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["vendor_missing"]);
    assert_eq!(
        problems[0].hint.as_deref(),
        Some("Run pendevo composer install")
    );
    // A composer.json that asks for no packages needs no vendor/.
    fixture.write("composer.json", r#"{"require":{"php":">=8.1"}}"#);
    assert_eq!(check_project(&project, &inputs()), Vec::new());
}

// Node.js and Bun projects.

#[test]
fn a_missing_package_json_is_told() {
    let fixture = next("package-gone");
    fixture.remove("package.json");
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["package_json_missing"]);
    assert_eq!(problems[0].text, "package.json is gone");
}

#[test]
fn a_framework_that_changed_is_told() {
    let fixture = next("framework");
    fixture.write(
        "package.json",
        r#"{"scripts":{"dev":"nuxt dev"},"dependencies":{"nuxt":"^4.0.0","vue":"^3.5.0"}}"#,
    );
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["framework_mismatch"]);
    assert_eq!(
        problems[0].text,
        "Created as Next.js, but package.json has nuxt, not next"
    );
    assert_eq!(problems[0].found, "package.json: nuxt, vue");
    fixture.write(
        "package.json",
        r#"{"scripts":{"dev":"astro dev"},"dependencies":{"astro":"5"}}"#,
    );
    let problems = check_project(&project, &inputs());
    assert_eq!(
        problems[0].text,
        "Created as Next.js, but package.json has no next"
    );
}

#[test]
fn a_start_command_whose_script_is_gone_is_told() {
    let fixture = next("script");
    fixture.write(
        "package.json",
        r#"{"scripts":{"start":"next start","build":"next build"},"dependencies":{"next":"16.0.0"}}"#,
    );
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["script_missing"]);
    assert_eq!(
        problems[0].text,
        "The start command runs the dev script, but package.json has no dev script"
    );
    assert_eq!(
        problems[0].found,
        "npm run dev -- -p {port} -H 127.0.0.1; scripts: build, start"
    );
}

#[test]
fn a_node_that_does_not_fit_the_folder_is_told() {
    let fixture = next("node-version");
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    let mut old_node = inputs();
    old_node.node_version = Some("18.20.8".to_owned());
    let problems = check_project(&project, &old_node);
    assert_eq!(codes(&problems), ["node_version"]);
    assert_eq!(problems[0].text, "Node.js 18.20.8 does not fit this folder");
    assert_eq!(problems[0].found, "package.json engines.node >=20.9.0");
    fixture.write(".nvmrc", "v22\n");
    let problems = check_project(&project, &inputs());
    assert_eq!(problems[0].found, ".nvmrc v22");
    // lts/* and LTS names are skipped.
    for line in ["lts/*", "lts/iron", "node"] {
        fixture.write(".nvmrc", line);
        assert_eq!(check_project(&project, &inputs()), Vec::new(), "{line}");
    }
    // A Bun project is not checked against Node.js ranges.
    let project = js_project(Template::NextJs, JsEngine::Bun, &fixture.folder);
    fixture.remove("package-lock.json");
    fixture.write("bun.lock", "");
    assert_eq!(check_project(&project, &old_node), Vec::new());
}

#[test]
fn a_lockfile_of_another_package_manager_is_told() {
    let fixture = next("lockfile");
    fixture.write("pnpm-lock.yaml", "");
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["other_lockfile"]);
    assert_eq!(
        problems[0].text,
        "package-lock.json is npm's lockfile, but the project installs with pnpm"
    );
    assert_eq!(problems[0].found, "package-lock.json, pnpm-lock.yaml");
    assert_eq!(
        problems[0].hint.as_deref(),
        Some("Remove package-lock.json if the project no longer uses it")
    );
    // A Bun project with npm's lockfile.
    fixture.remove("pnpm-lock.yaml");
    let project = js_project(Template::NextJs, JsEngine::Bun, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(
        problems[0].text,
        "package-lock.json is npm's lockfile, but the project installs with Bun"
    );
}

#[test]
fn missing_node_modules_is_a_note_after_the_problems() {
    let fixture = next("node-modules");
    fixture.remove("node_modules/");
    fixture.write("yarn.lock", "");
    let project = js_project(Template::NextJs, JsEngine::Node, &fixture.folder);
    let problems = check_project(&project, &inputs());
    assert_eq!(codes(&problems), ["other_lockfile", "node_modules_missing"]);
    let note = &problems[1];
    assert_eq!(note.severity, Severity::Note);
    assert_eq!(
        note.text,
        "node_modules/ is missing; the packages are installed on the next start"
    );
}

#[test]
fn problems_serialise_with_their_code_and_severity() {
    let problem = Problem::note(ProblemCode::NodeModulesMissing, "text", "found");
    let json = serde_json::to_value(&problem).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "code": "node_modules_missing",
            "severity": "note",
            "text": "text",
            "found": "found"
        })
    );
    let json = serde_json::to_value(problem.with_hint("hint")).unwrap();
    assert_eq!(json["hint"], "hint");
}
