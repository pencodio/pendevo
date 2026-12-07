//! Fixtures of the project check (design updates BA): 1.1t, 1.3o, 1.3p, 1.3pb and the grey
//! band of a project with only notes.

use pendevo_core::api::Snapshot;
use pendevo_core::project_check::{Problem, ProblemCode, Severity};

/// Gives a project what the project check found on a screen: crm-laravel four problems (1.1t,
/// 1.3o, 1.3p), shop-next one problem and one note (1.3pb), and landing-nuxt only a note
/// ("1.3-good-to-know" and its dialog "1.3-good-to-know-dialog", not design screens).
///
/// * `snapshot` - the snapshot to change.
/// * `screen` - the screen number.
pub(super) fn needs_a_look(snapshot: &mut Snapshot, screen: &str) {
    let (name, problems) = match screen {
        "1.1t" | "1.3o" | "1.3p" => (
            "crm-laravel",
            vec![
                problem(
                    ProblemCode::IndexMissing,
                    "The web root has no index file",
                    "no index.php or index.html in public/",
                    None,
                ),
                problem(
                    ProblemCode::PhpVersion,
                    "PHP 8.4.15 does not fit composer.json",
                    "config.platform.php 8.2.27",
                    Some("Pick a PHP that fits in Project settings"),
                ),
                problem(
                    ProblemCode::ConfigDatabase,
                    "The database crm is not on mysql-8.4",
                    "DB_DATABASE=crm; mysql-8.4 has analytics, blog, forum, shop, shop_test, \
                     wp_dev, …",
                    Some("Run pendevo db create crm --instance mysql-8.4"),
                ),
                problem(
                    ProblemCode::VendorMissing,
                    "vendor/ is missing while composer.json is there",
                    "composer.json, no vendor/",
                    Some("Run pendevo composer install"),
                ),
            ],
        ),
        "1.3pb" => (
            "shop-next",
            vec![
                problem(
                    ProblemCode::OtherLockfile,
                    "package-lock.json is npm's lockfile, but the project installs with yarn",
                    "package-lock.json, yarn.lock",
                    Some("Remove package-lock.json if the project no longer uses it"),
                ),
                node_modules_note(),
            ],
        ),
        "1.3-good-to-know" | "1.3-good-to-know-dialog" => {
            ("landing-nuxt", vec![node_modules_note()])
        }
        _ => return,
    };
    if let Some(view) = snapshot
        .projects
        .iter_mut()
        .find(|view| view.name() == name)
    {
        view.problems = problems;
    }
}

/// Returns a problem as the check gives it.
///
/// * `code` - the problem's code.
/// * `text` - what is wrong.
/// * `found` - what was found.
/// * `hint` - what the user can do.
fn problem(code: ProblemCode, text: &str, found: &str, hint: Option<&str>) -> Problem {
    Problem {
        code,
        severity: Severity::Problem,
        text: text.to_owned(),
        found: found.to_owned(),
        hint: hint.map(str::to_owned),
    }
}

/// Returns the note of a Node.js project whose packages are not installed yet.
fn node_modules_note() -> Problem {
    Problem {
        code: ProblemCode::NodeModulesMissing,
        severity: Severity::Note,
        text: "node_modules/ is missing; the packages are installed on the next start".to_owned(),
        found: "package.json, no node_modules/".to_owned(),
        hint: None,
    }
}
