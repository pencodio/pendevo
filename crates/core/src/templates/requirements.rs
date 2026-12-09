//! What each template needs (roadmap milestone 36): the oldest Node.js a template runs on, from
//! `assets/templates.json` (compiled into the exe), and the check of `engines.node` in the
//! `package.json` a scaffolder just wrote, which stops a create on a Node.js that is too old.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;

use super::template_label;
use super::versions::{Dialect, VersionRange, range_floor};
use crate::project::Template;

/// The built-in requirements, compiled into the exe.
const BUILT_IN: &str = include_str!("../../../../assets/templates.json");

/// The schema number this PenDevo reads. A file with another number gives no requirements.
pub const SCHEMA: u32 = 1;

/// The file `assets/templates.json`.
#[derive(Debug, Default, Deserialize)]
struct TemplatesFile {
    schema: u32,
    /// `engines.node` of each npm package that runs a template, by package name.
    #[serde(default)]
    node_engines: BTreeMap<String, String>,
}

/// One `engines.node` range, read once.
#[derive(Debug)]
struct Requirement {
    /// The range as npm writes it.
    range_text: String,
    range: VersionRange,
    /// The range as shown to the user.
    text: String,
}

/// Returns the requirements by npm package, read once. A broken file or a range that cannot
/// be read gives no requirement, so every Node.js is let through; a unit test keeps the
/// built-in file valid.
fn requirements() -> &'static BTreeMap<String, Requirement> {
    static REQUIREMENTS: OnceLock<BTreeMap<String, Requirement>> = OnceLock::new();
    REQUIREMENTS.get_or_init(|| {
        let file = match serde_json::from_str::<TemplatesFile>(BUILT_IN) {
            Ok(file) if file.schema == SCHEMA => file,
            _ => TemplatesFile::default(),
        };
        let mut list = BTreeMap::new();
        for (package, range_text) in file.node_engines {
            let Ok(range) = VersionRange::parse(&range_text, Dialect::Npm) else {
                continue;
            };
            let text = minimum_text(&range_text);
            list.insert(
                package,
                Requirement {
                    range_text,
                    range,
                    text,
                },
            );
        }
        list
    })
}

/// The oldest Node.js a template runs on, from the docs of what it runs: Next.js, Nuxt, and
/// Vite (also for Laravel, whose dev server is Vite). Their scaffolders run with `npx --yes`
/// or `npm create`, which need npm 7 (Node 15) anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeMinimum {
    /// The range as npm writes it, such as "^20.19.0 || >=22.12.0".
    pub range_text: &'static str,
    range: &'static VersionRange,
    /// The minimum as shown to the user, such as "20.19+ or 22.12+".
    pub text: &'static str,
}

impl NodeMinimum {
    /// Returns whether a Node.js version is new enough. A version that cannot be read is
    /// let through.
    ///
    /// * `version` - the version, such as "20.18.1".
    pub fn allows(&self, version: &str) -> bool {
        if crate::node::major_minor(version).is_none() {
            return true;
        }
        self.range.allows(version)
    }
}

/// Returns the npm package whose `engines.node` a template follows.
///
/// * `template` - the template.
fn package_of(template: Template) -> Option<&'static str> {
    match template {
        Template::NextJs => Some("next"),
        Template::Nuxt => Some("nuxt"),
        Template::Vite | Template::Laravel => Some("vite"),
        Template::Blank | Template::Joomla | Template::WordPress | Template::Existing => None,
    }
}

/// Returns the oldest Node.js a template runs on, or `None` when any version does.
///
/// * `template` - the template.
pub fn node_minimum(template: Template) -> Option<NodeMinimum> {
    let requirement = requirements().get(package_of(template)?)?;
    Some(NodeMinimum {
        range_text: &requirement.range_text,
        range: &requirement.range,
        text: &requirement.text,
    })
}

/// Returns a range as the user reads it: the lowest version of each alternative with "+",
/// such as "20.19+ or 22.12+" for "^20.19.0 || >=22.12.0" and "22+" for ">=22.0.0".
///
/// * `range` - the range as npm writes it.
pub fn minimum_text(range: &str) -> String {
    let floors: Vec<String> = range
        .split("||")
        .map(|alternative| short_version(&range_floor(alternative)))
        .filter(|floor| !floor.is_empty())
        .map(|floor| format!("{floor}+"))
        .collect();
    floors.join(" or ")
}

/// Returns a version without its trailing ".0" parts: "22.12.0" is "22.12", "22.0.0" is "22".
///
/// * `version` - the version.
fn short_version(version: &str) -> String {
    let mut short = version;
    while short.contains('.') {
        match short.strip_suffix(".0") {
            Some(rest) => short = rest,
            None => break,
        }
    }
    short.to_owned()
}

/// Checks `engines.node` of the `package.json` a template's scaffolder just wrote against the
/// project's Node.js, so a create stops on a Node.js the new project does not run on. A
/// missing file, field or range PenDevo cannot read, or a version it cannot read, lets the
/// create go on. Blank and Existing folder are never checked.
///
/// * `folder` - the project folder.
/// * `template` - the template.
/// * `node_version` - the project's Node.js version, such as "20.19.0".
///
/// Returns nothing when the Node.js fits, or the message for the user.
pub fn check_scaffolded_engines(
    folder: &Path,
    template: Template,
    node_version: &str,
) -> Result<(), String> {
    if matches!(template, Template::Blank | Template::Existing) {
        return Ok(());
    }
    let Ok(text) = std::fs::read_to_string(folder.join("package.json")) else {
        return Ok(());
    };
    let Ok(package) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    let Some(engines) = package
        .pointer("/engines/node")
        .and_then(|value| value.as_str())
    else {
        return Ok(());
    };
    let Ok(range) = VersionRange::parse(engines, Dialect::Npm) else {
        return Ok(());
    };
    if crate::node::major_minor(node_version).is_none() || range.allows(node_version) {
        return Ok(());
    }
    Err(format!(
        "This {} needs Node.js {}; the project uses {node_version}. Install Node.js {} in \
         Components and create it again.",
        template_label(template),
        needs_text(engines),
        newest_major(engines)
    ))
}

/// Returns what a range asks for, for the message: "22.12 or newer" for ">=22.12.0", and the
/// lowest version of each alternative otherwise ("20.19+ or 22.12+").
///
/// * `range` - the range as npm writes it.
fn needs_text(range: &str) -> String {
    let trimmed = range.trim();
    let single_lower_bound =
        !trimmed.contains("||") && trimmed.starts_with(">=") && !trimmed[2..].trim().contains(' ');
    if single_lower_bound {
        let floor = short_version(&range_floor(trimmed));
        if !floor.is_empty() {
            return format!("{floor} or newer");
        }
    }
    let text = minimum_text(trimmed);
    if text.is_empty() {
        trimmed.to_owned()
    } else {
        text
    }
}

/// Returns the major version of the newest alternative of a range, the Node.js to install:
/// "22" for "^20.19.0 || >=22.12.0".
///
/// * `range` - the range as npm writes it.
fn newest_major(range: &str) -> String {
    range
        .split("||")
        .filter_map(|alternative| {
            range_floor(alternative)
                .split('.')
                .next()
                .and_then(|major| major.parse::<u64>().ok())
        })
        .max()
        .map(|major| major.to_string())
        .unwrap_or_else(|| "a newer".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in file reads, has the schema this PenDevo knows, and every range reads.
    #[test]
    fn the_built_in_file_is_valid() {
        let file: TemplatesFile = serde_json::from_str(BUILT_IN).unwrap();
        assert_eq!(file.schema, SCHEMA);
        for package in ["next", "nuxt", "vite"] {
            let range = &file.node_engines[package];
            assert!(VersionRange::parse(range, Dialect::Npm).is_ok(), "{range}");
        }
        assert_eq!(requirements().len(), file.node_engines.len());
    }

    #[test]
    fn node_templates_need_the_node_their_docs_name() {
        let next = node_minimum(Template::NextJs).unwrap();
        assert_eq!(next.text, "20.9+");
        assert!(!next.allows("18.20.8"));
        assert!(!next.allows("20.8.1"));
        assert!(next.allows("20.9.0"));
        assert!(next.allows("21.7.3"));
        assert!(next.allows("24.11.0"));
        let vite = node_minimum(Template::Vite).unwrap();
        assert_eq!(vite.text, "20.19+ or 22.12+");
        assert!(!vite.allows("14.21.3"));
        assert!(!vite.allows("20.18.3"));
        assert!(vite.allows("20.19.0"));
        assert!(!vite.allows("21.7.3"));
        assert!(!vite.allows("22.11.0"));
        assert!(vite.allows("22.12.0"));
        assert!(vite.allows("25.1.0"));
        assert_eq!(node_minimum(Template::Laravel), Some(vite));
        let nuxt = node_minimum(Template::Nuxt).unwrap();
        assert_eq!(nuxt.text, "22.22.3+ or 24.15+ or 26+");
        assert!(!nuxt.allows("20.19.5"));
        assert!(!nuxt.allows("22.0.0"));
        assert!(nuxt.allows("22.22.3"));
        assert!(!nuxt.allows("23.11.1"));
        assert!(!nuxt.allows("24.14.0"));
        assert!(nuxt.allows("24.15.0"));
        assert!(nuxt.allows("26.0.0"));
        assert!(nuxt.allows(""));
        assert_eq!(node_minimum(Template::Blank), None);
        assert_eq!(node_minimum(Template::Existing), None);
        assert_eq!(node_minimum(Template::WordPress), None);
    }

    #[test]
    fn ranges_read_as_the_user_reads_them() {
        assert_eq!(minimum_text(">=20.9.0"), "20.9+");
        assert_eq!(minimum_text("^20.19.0 || >=22.12.0"), "20.19+ or 22.12+");
        assert_eq!(minimum_text(">=22.0.0"), "22+");
        assert_eq!(minimum_text(">=20.10"), "20.10+");
        assert_eq!(needs_text(">=22.12.0"), "22.12 or newer");
        assert_eq!(needs_text("^20.19.0 || >=22.12.0"), "20.19+ or 22.12+");
        assert_eq!(newest_major("^20.19.0 || >=22.12.0"), "22");
        assert_eq!(newest_major(">=18"), "18");
    }

    /// Writes a package.json into a fresh folder and returns the folder.
    fn package_folder(name: &str, package: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pendevo-engines-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("package.json"), package).unwrap();
        folder
    }

    #[test]
    fn a_scaffold_that_needs_a_newer_node_stops_the_create() {
        let folder = package_folder("newer", r#"{"engines":{"node":">=22.12.0"}}"#);
        assert_eq!(
            check_scaffolded_engines(&folder, Template::NextJs, "20.19.0").unwrap_err(),
            "This Next.js needs Node.js 22.12 or newer; the project uses 20.19.0. Install \
             Node.js 22 in Components and create it again."
        );
        assert!(check_scaffolded_engines(&folder, Template::NextJs, "22.12.0").is_ok());
        assert!(check_scaffolded_engines(&folder, Template::NextJs, "24.11.1").is_ok());
        // Laravel checks its package.json too; Blank and Existing folder never do.
        assert!(check_scaffolded_engines(&folder, Template::Laravel, "20.19.0").is_err());
        assert!(check_scaffolded_engines(&folder, Template::Existing, "20.19.0").is_ok());
        assert!(check_scaffolded_engines(&folder, Template::Blank, "20.19.0").is_ok());
        // A version PenDevo cannot read is let through.
        assert!(check_scaffolded_engines(&folder, Template::NextJs, "").is_ok());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_range_with_two_lines_names_both() {
        let folder = package_folder("two", r#"{"engines":{"node":"^20.19.0 || >=22.12.0"}}"#);
        assert_eq!(
            check_scaffolded_engines(&folder, Template::Vite, "21.7.3").unwrap_err(),
            "This Vite needs Node.js 20.19+ or 22.12+; the project uses 21.7.3. Install \
             Node.js 22 in Components and create it again."
        );
        assert!(check_scaffolded_engines(&folder, Template::Vite, "20.19.5").is_ok());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_package_json_without_a_readable_range_lets_the_create_go_on() {
        for (name, package) in [
            ("none", r#"{"name":"web"}"#),
            ("broken", "{ not json"),
            ("odd", r#"{"engines":{"node":"lts/hydrogen"}}"#),
            ("number", r#"{"engines":{"node":22}}"#),
        ] {
            let folder = package_folder(name, package);
            assert!(
                check_scaffolded_engines(&folder, Template::Nuxt, "18.20.8").is_ok(),
                "{name}"
            );
            let _ = std::fs::remove_dir_all(&folder);
        }
        let missing =
            std::env::temp_dir().join(format!("pendevo-engines-missing-{}", std::process::id()));
        assert!(check_scaffolded_engines(&missing, Template::Nuxt, "18.20.8").is_ok());
    }
}
