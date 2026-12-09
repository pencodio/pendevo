//! The update contract (docs/update-contract.md, roadmap 36.5) against saved samples of the
//! first release: its GitHub Releases API answer and `pendevo-manifest.json` must still be read
//! by the current update check, and a data folder as that release writes it must still load
//! with nothing lost.
//!
//! The samples are in `tests/samples/release-0.1`. No release was published when they were
//! saved, so they have the shape PenDevo 0.1.0 publishes and writes (the "0.1 shape"): the API
//! answer as GitHub gives it for a release made by the release workflow, the manifest as
//! `scripts/make-release.ps1` writes it on GitHub Actions (PowerShell 7), and the data folder as
//! the 0.1.0 code saved it. Never change a sample to fit new code: a sample that no longer loads
//! means an old PenDevo's data or releases would break.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops at the first failure"
)]

use std::path::{Path, PathBuf};

use pendevo_core::builds::registry::Registry;
use pendevo_core::catalog::{CACHE_FILE, read_cache};
use pendevo_core::databases::instance::load_instances;
use pendevo_core::project;
use pendevo_core::settings::Settings;
use pendevo_core::update::check::{UpdateState, read_latest_release, read_release_manifest};
use pendevo_core::update::manifest::parse_manifest;
use serde_json::Value;

/// The API answer for the first release (`releases/latest`).
const LATEST_RELEASE: &str = include_str!("../samples/release-0.1/github-latest-release.json");
/// The first release's `pendevo-manifest.json`.
const MANIFEST: &str = include_str!("../samples/release-0.1/pendevo-manifest.json");
/// The version that wrote the data folder sample.
const SAMPLE_VERSION: &str = "0.1.0";

/// Returns the data folder sample.
pub(crate) fn sample_data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/samples/release-0.1/data")
}

/// Copies the data folder sample into a fresh folder, so loading it cannot change the sample.
///
/// * `name` - the test's name, for the folder.
///
/// Returns the copy's data folder.
fn copy_of_sample(name: &str) -> PathBuf {
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("samples-0.1-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&target);
    copy_folder(&sample_data(), &target);
    target
}

/// Copies a folder with everything in it.
///
/// * `from` - the folder to copy.
/// * `to` - where the copy goes.
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_folder(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// Reads a JSON file of the sample.
///
/// * `relative` - the file, relative to the data folder sample.
fn sample_json(relative: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(sample_data().join(relative)).unwrap()).unwrap()
}

/// Lists what of `old` is missing or different in `new`: every field of the old file must
/// still be there with the same value. Fields `new` adds are fine, and an old `null` may be
/// left out.
///
/// * `old` - the value as the old version wrote it.
/// * `new` - the value as the current version keeps it.
/// * `at` - where in the file, for the messages.
/// * `lost` - the list the differences are added to.
fn find_lost(old: &Value, new: &Value, at: &str, lost: &mut Vec<String>) {
    match (old, new) {
        (Value::Object(old_fields), Value::Object(new_fields)) => {
            for (key, old_value) in old_fields {
                let place = format!("{at}.{key}");
                match new_fields.get(key) {
                    Some(new_value) => find_lost(old_value, new_value, &place, lost),
                    None if old_value.is_null() => {}
                    None => lost.push(format!("{place} is gone (was {old_value})")),
                }
            }
        }
        (Value::Array(old_items), Value::Array(new_items)) => {
            if old_items.len() != new_items.len() {
                lost.push(format!(
                    "{at} has {} items, was {}",
                    new_items.len(),
                    old_items.len()
                ));
                return;
            }
            for (index, (old_item, new_item)) in old_items.iter().zip(new_items).enumerate() {
                find_lost(old_item, new_item, &format!("{at}[{index}]"), lost);
            }
        }
        _ => {
            if old != new {
                lost.push(format!("{at} is {new}, was {old}"));
            }
        }
    }
}

/// Fails when anything of `old` is missing or different in `new`.
///
/// * `file` - the file, for the message.
/// * `old` - the sample.
/// * `new` - what the current version loaded, as JSON.
pub(crate) fn assert_nothing_lost(file: &str, old: &Value, new: &Value) {
    let mut lost = Vec::new();
    find_lost(old, new, file, &mut lost);
    assert!(lost.is_empty(), "{file} lost data:\n{}", lost.join("\n"));
}

#[test]
fn the_first_release_is_offered_from_its_api_answer_and_manifest() {
    let release = read_latest_release(LATEST_RELEASE, "0.0.1")
        .unwrap()
        .expect("0.1.0 is newer than 0.0.1");
    assert_eq!(release.version, "0.1.0");
    assert_eq!(release.published, "2026-12-06");
    assert_eq!(
        release.manifest_url,
        "https://github.com/pencodio/pendevo/releases/download/v0.1.0/pendevo-manifest.json"
    );
    let update = read_release_manifest(release, MANIFEST).unwrap();
    assert_eq!(update.version, "0.1.0");
    assert_eq!(update.manifest.file, "pendevo-0.1.0-windows-x64.zip");
    assert_eq!(update.manifest.size, 9_876_543);
    assert_eq!(
        update.zip_url,
        "https://github.com/pencodio/pendevo/releases/download/v0.1.0/pendevo-0.1.0-windows-x64.zip"
    );
    assert_eq!(
        update.page,
        "https://github.com/pencodio/pendevo/releases/tag/v0.1.0"
    );
    assert!(
        update.notes.starts_with("## PenDevo 0.1.0"),
        "{}",
        update.notes
    );

    // The running version itself, or a newer one, is up to date.
    assert_eq!(read_latest_release(LATEST_RELEASE, "0.1.0").unwrap(), None);
    assert_eq!(read_latest_release(LATEST_RELEASE, "0.2.0").unwrap(), None);
}

#[test]
fn the_first_manifest_reads_with_either_line_ending() {
    let unix = MANIFEST.replace("\r\n", "\n");
    let windows = unix.replace('\n', "\r\n");
    for text in [unix, windows] {
        let manifest = parse_manifest(&text).unwrap();
        assert_eq!(manifest.version, "0.1.0");
        assert_eq!(manifest.size, 9_876_543);
        assert_eq!(manifest.sha256.len(), 64);
    }
}

#[test]
fn the_first_data_folder_loads_with_nothing_lost() {
    let data = copy_of_sample("load");

    let settings = Settings::load(&data).unwrap();
    assert_eq!(settings.editor, "code");
    assert_nothing_lost(
        "settings.json",
        &sample_json("settings.json"),
        &serde_json::to_value(&settings).unwrap(),
    );

    let (projects, broken) = project::load_all(&data);
    assert!(broken.is_empty(), "{broken:?}");
    let names: Vec<&str> = projects
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(names, ["shop", "web"]);
    for loaded in &projects {
        let file = format!("projects/{}/project.json", loaded.name);
        assert_nothing_lost(
            &file,
            &sample_json(&file),
            &serde_json::to_value(loaded).unwrap(),
        );
    }

    let instances = load_instances(&data).unwrap();
    assert_eq!(instances.len(), 2);
    assert_nothing_lost(
        "instances.json",
        &sample_json("instances.json")["instances"],
        &serde_json::to_value(&instances).unwrap(),
    );

    let registry = Registry::load(&data.join("bin"));
    assert_eq!(registry.builds.len(), 3);
    assert_nothing_lost(
        "builds.json",
        &sample_json("builds.json"),
        &serde_json::to_value(&registry).unwrap(),
    );

    let cached = read_cache(&data);
    assert_eq!(cached.len(), 2);
    let cache_sample = sample_json(CACHE_FILE);
    assert_eq!(cache_sample["schema"], 1);
    assert_nothing_lost(
        CACHE_FILE,
        &cache_sample["releases"],
        &serde_json::to_value(&cached).unwrap(),
    );

    // Loaded as by the version that wrote it: the found release and the up-to-date check are
    // about the running version, and are meant to be dropped by a newer one.
    let state = UpdateState::load(&data, SAMPLE_VERSION);
    assert_eq!(
        state
            .available
            .as_ref()
            .map(|update| update.version.as_str()),
        Some("0.2.0")
    );
    assert_nothing_lost(
        "update-check.json",
        &sample_json("update-check.json"),
        &serde_json::to_value(&state).unwrap(),
    );
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn the_first_data_folder_saved_again_keeps_everything() {
    // A load and save by the current version (as the app does on its first start after the
    // update) still holds every field of the old files.
    let data = copy_of_sample("save");
    Settings::load(&data).unwrap().save(&data).unwrap();
    let (projects, _) = project::load_all(&data);
    for loaded in &projects {
        project::save(&data, loaded).unwrap();
    }
    let instances = load_instances(&data).unwrap();
    pendevo_core::databases::instance::save_instances(&data, &instances).unwrap();
    Registry::load(&data.join("bin"))
        .save(&data.join("bin"))
        .unwrap();
    UpdateState::load(&data, SAMPLE_VERSION)
        .save(&data)
        .unwrap();

    for file in [
        "settings.json",
        "projects/shop/project.json",
        "projects/web/project.json",
        "instances.json",
        "builds.json",
        "update-check.json",
    ] {
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(data.join(file)).unwrap()).unwrap();
        assert_nothing_lost(file, &sample_json(file), &saved);
    }
    let _ = std::fs::remove_dir_all(&data);
}
