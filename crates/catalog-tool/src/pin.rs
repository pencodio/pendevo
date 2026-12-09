//! Pinning one file: its SHA-256 (checked against the official one when the source publishes
//! it), its size, and a look inside the archive. Also the `pin` command, which pins one file
//! by hand (`scripts/pin-component.ps1`).

use pendevo_core::catalog::{ArchiveKind, ComponentKind, Release, validate};

use crate::archive;
use crate::catalog_doc::{CatalogDoc, release_entry};
use crate::json;
use crate::net::Net;
use crate::report::Report;

/// Fills in the SHA-256, its source and the size of a release. A file the catalog already
/// pins at the same address is not downloaded again.
///
/// * `net` - the network.
/// * `known` - the catalog as it was before this run.
/// * `release` - the release; its `urls` say what to download.
/// * `official` - the SHA-256 the source publishes, when it publishes one.
///
/// Returns an error when the download fails, does not match the official SHA-256 or does not
/// hold the component where PenDevo installs it.
pub fn pin(
    net: &Net,
    known: &CatalogDoc,
    release: &mut Release,
    official: Option<&str>,
) -> Result<(), String> {
    let official = official.map(str::to_ascii_lowercase);
    if let Some(first) = release.urls.first()
        && let Some(pinned) = known.pinned(release.kind, first)
        && (official.is_none() || pinned.sha256 == official)
    {
        release.sha256 = pinned.sha256;
        release.sha256_source = pinned.sha256_source;
        release.size = pinned.size;
        return Ok(());
    }
    let fetched = net.fetch(&release.urls)?;
    if let Some(expected) = &official
        && *expected != fetched.sha256
    {
        return Err(format!(
            "{} does not match its official SHA-256 (expected {expected}, got {})",
            release.urls.first().cloned().unwrap_or_default(),
            fetched.sha256
        ));
    }
    archive::check(release, &fetched.path)?;
    release.sha256 = Some(fetched.sha256.clone());
    release.sha256_source = match official {
        Some(_) => None,
        None => Some("pendevo".to_owned()),
    };
    release.size = Some(fetched.size);
    validate(release)
}

/// What the `pin` command was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinRequest {
    pub kind: ComponentKind,
    pub url: String,
    /// The version; guessed from the file name when not given.
    pub version: Option<String>,
    /// The official SHA-256 to check the download against.
    pub sha256: Option<String>,
    /// Adds the entry to the catalog instead of only printing it.
    pub add: bool,
}

/// Pins one file by hand: downloads it, builds the catalog entry from the newest entry of the
/// same line (or of the component), prints it, and adds it to the catalog when asked.
///
/// * `net` - the network.
/// * `document` - the catalog.
/// * `request` - what to pin.
/// * `report` - where an added entry is noted.
///
/// Returns the entry as JSON text.
pub fn pin_by_hand(
    net: &Net,
    document: &mut CatalogDoc,
    request: &PinRequest,
    report: &mut Report,
) -> Result<String, String> {
    let file_name = request
        .url
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    let version = match &request.version {
        Some(version) => version.clone(),
        None => guess_version(request.kind, &file_name).ok_or_else(|| {
            format!("cannot tell the version from {file_name}; give it with --version")
        })?,
    };
    let mut release = new_release(document, request.kind, &version, &request.url, &file_name);
    // A file pinned by hand is always downloaded and checked, even when the catalog has it.
    let empty = CatalogDoc::parse(r#"{"schema": 1, "releases": []}"#)?;
    pin(net, &empty, &mut release, request.sha256.as_deref())?;
    let text = json::to_text(&release_entry(&release));
    if request.add {
        document.put(&release, report);
    }
    Ok(text)
}

/// Builds the entry for a file pinned by hand: a copy of the newest entry of the same line, or
/// of the component, with the new version and address; a plain entry when the component has
/// none.
fn new_release(
    document: &CatalogDoc,
    kind: ComponentKind,
    version: &str,
    url: &str,
    file_name: &str,
) -> Release {
    let mut same_kind: Vec<Release> = document
        .releases()
        .into_iter()
        .filter(|release| release.kind == kind)
        .collect();
    same_kind.sort_by(|first, second| {
        pendevo_core::catalog::compare_versions(&second.version, &first.version)
    });
    let line = crate::catalog_doc::line(kind, version);
    let template = same_kind
        .iter()
        .find(|release| crate::catalog_doc::line(kind, &release.version) == line)
        .or(same_kind.first())
        .cloned();
    let mut release = match template {
        Some(template) => template,
        None => serde_json::from_value(serde_json::json!({
            "kind": kind,
            "version": version,
            "urls": [url],
        }))
        .unwrap_or_else(|_| plain_release(kind)),
    };
    release.version = version.to_owned();
    release.urls = vec![url.to_owned()];
    release.sha1 = None;
    release.support_until =
        pendevo_core::catalog::lifecycle::last_day(kind, version).map(str::to_owned);
    if file_name.ends_with(".zip") {
        release.archive = ArchiveKind::Zip;
    } else if file_name.ends_with(".tar.bz2") {
        release.archive = ArchiveKind::TarBz2;
    } else if release.archive != ArchiveKind::File {
        release.archive = ArchiveKind::File;
        release.file_name = Some(pendevo_core::builds::main_file_name(kind).to_owned());
    }
    if let Some(guess) = pendevo_core::builds::names::guess_from_folder_name(
        kind,
        file_name.trim_end_matches(".zip"),
    ) && let Some(arch) = guess.arch
    {
        release.arch = arch;
    }
    release
}

/// Returns an empty release of a component, used only if serde cannot build one.
fn plain_release(kind: ComponentKind) -> Release {
    Release {
        kind,
        version: String::new(),
        build: String::new(),
        urls: Vec::new(),
        sha256: None,
        sha256_source: None,
        sha1: None,
        arch: Default::default(),
        size: None,
        archive: ArchiveKind::Zip,
        root: None,
        skip: Vec::new(),
        file_name: None,
        lts: false,
        end_of_life_mark: false,
        support_until: None,
        note: None,
        archived: false,
    }
}

/// Guesses the version from a download's file name ("php-5.6.40-nts-Win32-VC11-x64.zip").
///
/// * `kind` - the component.
/// * `file_name` - the file name.
pub fn guess_version(kind: ComponentKind, file_name: &str) -> Option<String> {
    let stem = file_name
        .trim_end_matches(".zip")
        .trim_end_matches(".tar.bz2")
        .trim_end_matches(".pem");
    pendevo_core::builds::names::guess_from_folder_name(kind, stem).map(|guess| guess.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_guessed_from_file_names() {
        assert_eq!(
            guess_version(ComponentKind::Php, "php-5.6.40-nts-Win32-VC11-x64.zip").as_deref(),
            Some("5.6.40")
        );
        assert_eq!(
            guess_version(
                ComponentKind::Postgresql,
                "postgresql-19.0-3-windows-x64-binaries.zip"
            )
            .as_deref(),
            Some("19.0")
        );
        assert_eq!(
            guess_version(ComponentKind::CaBundle, "cacert-2026-12-03.pem").as_deref(),
            Some("2026-12-03")
        );
        assert_eq!(guess_version(ComponentKind::Nginx, "download.zip"), None);
    }

    #[test]
    fn a_hand_pinned_entry_copies_its_line() {
        let document = CatalogDoc::parse(crate::catalog_doc::tests::SMALL).unwrap();
        let release = new_release(
            &document,
            ComponentKind::Nginx,
            "1.28.4",
            "https://nginx.org/download/nginx-1.28.4.zip",
            "nginx-1.28.4.zip",
        );
        assert_eq!(release.build, "legacy");
        assert_eq!(
            release.urls,
            vec!["https://nginx.org/download/nginx-1.28.4.zip"]
        );
        let fresh = new_release(
            &document,
            ComponentKind::Php,
            "5.6.40",
            "https://windows.php.net/downloads/releases/archives/php-5.6.40-nts-Win32-VC11-x86.zip",
            "php-5.6.40-nts-Win32-VC11-x86.zip",
        );
        assert_eq!(fresh.arch, pendevo_core::builds::Arch::X86);
        assert_eq!(fresh.support_until.as_deref(), Some("2018-12-31"));
        assert_eq!(fresh.archive, ArchiveKind::Zip);
    }
}
