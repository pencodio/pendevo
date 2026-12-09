//! The checks of PHP projects: the web root and its index file, the PHP version against
//! `composer.json`, and `vendor/`.

use serde_json::Value;

use super::{CheckInputs, FolderView, Problem, ProblemCode};
use crate::templates::versions::{Dialect, VersionRange};

/// The files a web root is served from.
const INDEX_FILES: [&str; 3] = ["index.php", "index.html", "index.htm"];

/// Checks the web root, its index file and the PHP version.
///
/// * `view` - the folder.
/// * `inputs` - the project's PHP version.
/// * `problems` - where problems go.
pub(super) fn check(view: &FolderView, inputs: &CheckInputs, problems: &mut Vec<Problem>) {
    if !view.web_root.is_dir() {
        problems.push(
            Problem::new(
                ProblemCode::WebRootMissing,
                format!("The web root {} is gone", view.web_root_label),
                format!("no {} in the project folder", view.web_root_label),
            )
            .with_hint("Put the folder back, or change the web root in Project settings"),
        );
    } else if !INDEX_FILES
        .iter()
        .any(|name| view.web_root.join(name).is_file())
    {
        let place = if view.web_root_label.is_empty() {
            "the project folder".to_owned()
        } else {
            view.web_root_label.clone()
        };
        problems.push(Problem::new(
            ProblemCode::IndexMissing,
            "The web root has no index file",
            format!("no index.php or index.html in {place}"),
        ));
    }
    if let Some(version) = &inputs.php_version {
        check_version(view, version, problems);
    }
}

/// Checks the project's PHP against `require.php` and `config.platform.php` of
/// `composer.json`. A range or version PenDevo cannot read is skipped.
///
/// * `view` - the folder.
/// * `version` - the project's PHP version.
/// * `problems` - where problems go.
fn check_version(view: &FolderView, version: &str, problems: &mut Vec<Problem>) {
    if crate::node::major_minor(version).is_none() {
        return;
    }
    let Some(composer) = read_composer(view) else {
        return;
    };
    let mut failed = Vec::new();
    if let Some(php) = composer.pointer("/require/php").and_then(Value::as_str)
        && let Ok(range) = VersionRange::parse(php, Dialect::Composer)
        && !range.allows(version)
    {
        failed.push(format!("require.php {php}"));
    }
    if let Some(platform) = composer
        .pointer("/config/platform/php")
        .and_then(Value::as_str)
    {
        // The platform version is the PHP the dependencies were picked for: its line fits.
        let line: String = platform.split('.').take(2).collect::<Vec<_>>().join(".");
        if let Ok(range) = VersionRange::line(&line)
            && !range.allows(version)
        {
            failed.push(format!("config.platform.php {platform}"));
        }
    }
    if failed.is_empty() {
        return;
    }
    problems.push(
        Problem::new(
            ProblemCode::PhpVersion,
            format!("PHP {version} does not fit composer.json"),
            failed.join(", "),
        )
        .with_hint("Pick a PHP that fits in Project settings"),
    );
}

/// Tells when `composer.json` asks for packages and `vendor/` is missing.
///
/// * `view` - the folder.
/// * `problems` - where problems go.
pub(super) fn check_vendor(view: &FolderView, problems: &mut Vec<Problem>) {
    if view.folder.join("vendor").is_dir() {
        return;
    }
    let Some(composer) = read_composer(view) else {
        return;
    };
    let asks_for_packages = ["require", "require-dev"].iter().any(|key| {
        composer
            .get(*key)
            .and_then(Value::as_object)
            .is_some_and(|map| map.keys().any(|name| name.contains('/')))
    });
    if asks_for_packages {
        problems.push(
            Problem::new(
                ProblemCode::VendorMissing,
                "vendor/ is missing while composer.json is there",
                "composer.json, no vendor/",
            )
            .with_hint("Run pendevo composer install"),
        );
    }
}

/// Reads `composer.json`, or `None` when it is missing or not JSON.
///
/// * `view` - the folder.
fn read_composer(view: &FolderView) -> Option<Value> {
    if !view.has_composer {
        return None;
    }
    let text = std::fs::read_to_string(view.folder.join("composer.json")).ok()?;
    serde_json::from_str(&text).ok()
}
