//! Parked folders (design updates BC): the projects folder and `E:\work\clients` parked,
//! invoice-app found in the projects folder, api-2 found in the clients folder and numbered
//! because the projects folder's api has its name, and the Delete dialogs of 1.6b to 1.6d.

use std::path::PathBuf;

use pendevo_core::api::{CodeRemoval, ProjectStatus, SkippedFolder, Snapshot};
use pendevo_core::project::{NameTaken, ParkedOrigin, Template};
use pendevo_core::settings::WebServerKind;

use super::builders::{php, project, view};

/// The projects folder of the fixtures.
const WWW: &str = r"D:\PenDevo\www";

/// The second parked folder.
const CLIENTS: &str = r"E:\work\clients";

/// Turns the base snapshot into a parked folders screen: 1.1u, 4.1l, 1.6b, 1.6c or 1.6d.
///
/// * `snapshot` - the base snapshot.
/// * `screen` - the screen number.
pub(super) fn parked_screens(snapshot: &mut Snapshot, screen: &str) {
    let clients = PathBuf::from(CLIENTS);
    snapshot.settings.parked_folders = vec![clients.clone()];
    snapshot.parked.folders = vec![PathBuf::from(WWW), clients.clone()];

    let mut invoice = project(
        "invoice-app",
        Template::Existing,
        php("8.4.15", WebServerKind::Nginx, "1.30.8", 8086, 9121),
    );
    invoice.start_with = vec!["mysql-8.4".to_owned()];
    invoice.parked = Some(ParkedOrigin {
        folder: PathBuf::from(WWW),
        changed: false,
        opened: false,
        named: None,
    });
    let mut invoice = view(invoice, ProjectStatus::Stopped);
    if screen == "1.6c" {
        invoice.code_removal = Some(CodeRemoval::Refused(
            "the Recycle Bin cannot take it (it is too large for the Recycle Bin, or the \
             Recycle Bin of this drive deletes files at once)"
                .to_owned(),
        ));
    }
    let mut api = project(
        "api-2",
        Template::Existing,
        php("8.4.15", WebServerKind::Nginx, "1.30.8", 8087, 9125),
    );
    api.folder = clients.join("api");
    api.parked = Some(ParkedOrigin {
        folder: clients.clone(),
        changed: false,
        opened: false,
        named: Some(NameTaken {
            taken: "api".to_owned(),
            by: format!(r"{WWW}\api"),
        }),
    });
    let api = view(api, ProjectStatus::Stopped);
    snapshot.projects.insert(1, invoice);
    snapshot.projects.insert(2, api);

    for view in &mut snapshot.projects {
        let name = view.name().to_owned();
        match name.as_str() {
            // Two more projects of the clients folder.
            "blog-wp" | "crm-laravel" => view.project.folder = clients.join(&name),
            // A project outside the parked folders (1.6d).
            "legacy-site" => view.project.folder = PathBuf::from(r"E:\old\legacy-site"),
            _ => {}
        }
    }
    snapshot.parked.skipped = vec![
        SkippedFolder {
            folder: PathBuf::from(WWW).join("tools"),
            reason: "Nothing PenDevo can run yet: no composer.json, PHP files, package.json or \
                     HTML files. It is added once it has them."
                .to_owned(),
        },
        SkippedFolder {
            folder: clients.join("rust-cli"),
            reason: "PenDevo does not run this kind of project: Rust (Cargo.toml).".to_owned(),
        },
    ];
}
