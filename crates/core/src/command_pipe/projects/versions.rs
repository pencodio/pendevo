//! Picking the build versions of a create or a config change: from the typed value, the
//! repo's own rules or the default build, and the choices `pendevo create --list` prints.

use super::parse_web_server;
use crate::api::Snapshot;
use crate::catalog::{ComponentKind, Release};
use crate::command_pipe::components::missing_version;
use crate::command_pipe::protocol::{
    BuildChoices, ConfigChanges, CreateChoices, CreateRequest, Failure, PlannedBuild,
    TemplateChoice,
};
use crate::command_pipe::refused;
use crate::project::Template;
use crate::templates::choices::{
    TEMPLATES, VersionMatch, default_pin, match_version, nearest_versions, pick_in_range,
    pin_choices, template_word,
};
use crate::templates::repo::VersionRule;
use crate::templates::versions::range_floor;
use crate::templates::{NodeMinimum, needs_php, node_minimum, template_label};

/// A build picked for a project.
#[derive(Debug, Clone)]
pub(super) struct Picked {
    /// The build id, or the version to download.
    pub(super) pin: String,
    pub(super) version: String,
    /// The release to download first, when it is not installed.
    pub(super) download: Option<Release>,
    pub(super) from: String,
}

impl Picked {
    /// Returns the build as the plan lists it.
    ///
    /// * `kind` - the component.
    pub(super) fn planned(&self, kind: ComponentKind) -> PlannedBuild {
        PlannedBuild {
            component: kind.display_name().to_owned(),
            version: self.version.clone(),
            download: self.download.is_some(),
            size_bytes: self.download.as_ref().and_then(|release| release.size),
            from: self.from.clone(),
        }
    }
}

/// Picks the build a typed version names: an installed one, or a release to download.
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `typed` - what the user typed.
/// * `option` - the option it came with, such as `--php`.
///
/// Returns the build, or a not-found failure with the nearest versions and the steps to add
/// one by hand.
pub(super) fn pick_typed(
    snapshot: &Snapshot,
    kind: ComponentKind,
    typed: &str,
    option: &str,
) -> Result<Picked, Failure> {
    match match_version(&snapshot.components, kind, typed) {
        VersionMatch::Installed { pin, version } => Ok(Picked {
            pin,
            version,
            download: None,
            from: option.to_owned(),
        }),
        VersionMatch::Download(release) => Ok(Picked {
            pin: release.version.clone(),
            version: release.version.clone(),
            download: Some(*release),
            from: option.to_owned(),
        }),
        VersionMatch::NotFound { nearest } => Err(missing_version(snapshot, kind, typed, &nearest)),
    }
}

/// Turns what a lookup found into a picked build.
///
/// * `found` - an installed build or a release to download.
/// * `from` - where the choice comes from.
///
/// Returns the build, or `None` for a version that was not found.
pub(super) fn picked_from(found: VersionMatch, from: String) -> Option<Picked> {
    match found {
        VersionMatch::Installed { pin, version } => Some(Picked {
            pin,
            version,
            download: None,
            from,
        }),
        VersionMatch::Download(release) => Some(Picked {
            pin: release.version.clone(),
            version: release.version.clone(),
            download: Some(*release),
            from,
        }),
        VersionMatch::NotFound { .. } => None,
    }
}

/// Picks the build the repo's version ranges allow (roadmap 22.9): one that fits all of
/// them, an installed build before a download. When none fits them all, the last ranges
/// (the least binding) are left out one by one, with a warning each.
///
/// * `snapshot` - the components and settings.
/// * `kind` - the component.
/// * `rules` - the ranges, most binding first.
/// * `setting` - the default from Settings › Defaults, taken when the ranges allow it.
/// * `warnings` - gets a line for each range left out.
///
/// Returns the build, `None` when the repo names no range, or a not-found failure when not
/// even the first range fits anything PenDevo has.
pub(super) fn pick_by_rules(
    snapshot: &Snapshot,
    kind: ComponentKind,
    rules: &[VersionRule],
    setting: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<Option<Picked>, Failure> {
    if rules.is_empty() {
        return Ok(None);
    }
    for count in (1..=rules.len()).rev() {
        let used = &rules[..count];
        let allows = |version: &str| used.iter().all(|rule| rule.range.allows(version));
        let Some(found) = pick_in_range(&snapshot.components, kind, &allows, setting) else {
            continue;
        };
        let from: Vec<String> = used.iter().map(VersionRule::describe).collect();
        for dropped in &rules[count..] {
            warnings.push(format!(
                "{} was left out: no {} build PenDevo has fits it together with {}.",
                dropped.describe(),
                kind.display_name(),
                from.join(", ")
            ));
        }
        return Ok(picked_from(found, from.join(", ")));
    }
    let first = &rules[0];
    let nearest = nearest_versions(&snapshot.components, kind, &range_floor(&first.text));
    Err(missing_version(
        snapshot,
        kind,
        &format!("{} ({})", first.text, first.source),
        &nearest,
    ))
}

/// Returns whether anything PenDevo has fits the first range of the repo, so a create knows
/// to check the component's source first (roadmap 22.8a).
///
/// * `snapshot` - the components.
/// * `kind` - the component.
/// * `rules` - the ranges, most binding first.
pub(super) fn first_rule_fits(
    snapshot: &Snapshot,
    kind: ComponentKind,
    rules: &[VersionRule],
) -> bool {
    let Some(first) = rules.first() else {
        return true;
    };
    let allows = |version: &str| first.range.allows(version);
    pick_in_range(&snapshot.components, kind, &allows, None).is_some()
}

/// Returns the versions a create names, with their component, for the check of the ones
/// PenDevo does not list yet.
///
/// * `request` - what `pendevo create` asked for.
pub(super) fn create_versions(request: &CreateRequest) -> Vec<(ComponentKind, String)> {
    let mut versions = Vec::new();
    if let Some(php) = &request.php {
        versions.push((ComponentKind::Php, php.clone()));
    }
    if let Some(node) = &request.node
        && !node.eq_ignore_ascii_case("none")
    {
        versions.push((ComponentKind::Node, node.clone()));
    }
    if let Some(bun) = &request.bun {
        versions.push((ComponentKind::Bun, bun.clone()));
    }
    if let Some(js) = &request.js
        && let Some(version) = &js.version
    {
        let kind = if js.engine.eq_ignore_ascii_case("bun") {
            ComponentKind::Bun
        } else {
            ComponentKind::Node
        };
        versions.push((kind, version.clone()));
    }
    if let Some(typed) = &request.web_server
        && let Ok((kind, Some(version))) = parse_web_server(typed)
    {
        versions.push((kind.component(), version));
    }
    versions
}

/// Returns the versions a config change names, with their component, for the check of the
/// ones PenDevo does not list yet.
///
/// * `changes` - what `pendevo config` changes.
pub(super) fn config_versions(changes: &ConfigChanges) -> Vec<(ComponentKind, String)> {
    let mut versions = Vec::new();
    if let Some(php) = &changes.php {
        versions.push((ComponentKind::Php, php.clone()));
    }
    if let Some(node) = &changes.node
        && !node.eq_ignore_ascii_case("none")
    {
        versions.push((ComponentKind::Node, node.clone()));
    }
    if let Some(bun) = &changes.bun {
        versions.push((ComponentKind::Bun, bun.clone()));
    }
    if let Some(typed) = &changes.web_server
        && let Ok((kind, Some(version))) = parse_web_server(typed)
    {
        versions.push((kind.component(), version));
    }
    versions
}

/// Picks the build a project gets when no version is typed: the one Settings › Defaults
/// names, the newest installed, or the newest in the catalog.
///
/// * `snapshot` - the components and settings.
/// * `kind` - the component.
/// * `minimum` - the oldest Node.js the template runs on.
/// * `from` - where the choice comes from, for the plan.
///
/// Returns the build, or a refusal when nothing is installed or in the catalog.
pub(super) fn pick_default(
    snapshot: &Snapshot,
    kind: ComponentKind,
    minimum: Option<NodeMinimum>,
    from: &str,
) -> Result<Picked, Failure> {
    let defaults = &snapshot.settings.defaults;
    let setting = match kind {
        ComponentKind::Php => defaults.php.as_deref(),
        ComponentKind::Apache => defaults.apache.as_deref(),
        ComponentKind::Nginx => defaults.nginx.as_deref(),
        ComponentKind::Node => defaults.node.as_deref(),
        ComponentKind::Bun => defaults.bun.as_deref(),
        _ => None,
    };
    let Some(pin) = default_pin(&snapshot.components, kind, setting, minimum) else {
        return Err(refused(format!(
            "No {} build is installed or in PenDevo's catalog. Check for new versions on \
             PenDevo's Components page or with `pendevo components refresh {}`, then run the \
             command again.",
            kind.display_name(),
            crate::command_pipe::components::kind_word(kind)
        )));
    };
    let components = &snapshot.components;
    match components.build(kind, &pin) {
        Some(build) if build.is_usable() => Ok(Picked {
            version: build.version.clone(),
            pin,
            download: None,
            from: from.to_owned(),
        }),
        _ => {
            let release = components
                .releases(kind)
                .into_iter()
                .find(|release| release.version == pin)
                .cloned();
            Ok(Picked {
                version: pin.clone(),
                pin,
                download: release,
                from: from.to_owned(),
            })
        }
    }
}

/// Checks that a Node.js build is new enough for a template.
///
/// * `picked` - the Node.js build.
/// * `template` - the template.
pub(super) fn check_node_minimum(picked: &Picked, template: Template) -> Result<(), Failure> {
    if let Some(minimum) = node_minimum(template)
        && !minimum.allows(&picked.version)
    {
        return Err(refused(format!(
            "The {} template needs Node.js {}, and {} is older. Pick a newer one with --node \
             (pendevo create --list shows them).",
            template_label(template),
            minimum.text,
            picked.version
        )));
    }
    Ok(())
}

/// Builds the answer of `pendevo create --list`.
///
/// * `snapshot` - the engine's latest snapshot.
pub(in crate::command_pipe) fn create_choices(snapshot: &Snapshot) -> CreateChoices {
    let templates = TEMPLATES
        .iter()
        .map(|template| TemplateChoice {
            word: template_word(*template).to_owned(),
            label: template_label(*template).to_owned(),
            runtime: match needs_php(*template) {
                Some(true) => "php",
                Some(false) => "js",
                None => "any",
            }
            .to_owned(),
        })
        .collect();
    let defaults = &snapshot.settings.defaults;
    let mut builds = Vec::new();
    for (kind, setting) in [
        (ComponentKind::Php, &defaults.php),
        (ComponentKind::Apache, &defaults.apache),
        (ComponentKind::Nginx, &defaults.nginx),
        (ComponentKind::Node, &defaults.node),
        (ComponentKind::Bun, &defaults.bun),
    ] {
        let choices = pin_choices(&snapshot.components, kind, None);
        let default =
            default_pin(&snapshot.components, kind, setting.as_deref(), None).map(|pin| {
                choices
                    .iter()
                    .find(|choice| choice.pin == pin)
                    .map(|choice| choice.version.clone())
                    .unwrap_or(pin)
            });
        builds.push(BuildChoices {
            component: kind.display_name().to_owned(),
            installed: choices
                .iter()
                .filter(|choice| choice.installed)
                .map(|choice| choice.version.clone())
                .collect(),
            downloadable: choices
                .iter()
                .filter(|choice| !choice.installed)
                .map(|choice| choice.version.clone())
                .collect(),
            default,
        });
    }
    CreateChoices {
        templates,
        projects_folder: snapshot.folders.projects.clone(),
        builds,
        instances: snapshot
            .instances
            .iter()
            .map(|view| view.name().to_owned())
            .collect(),
    }
}
