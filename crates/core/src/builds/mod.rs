//! Builds: one folder in `<data>\bin\<component>\` each (design updates B, D, E, F).
//!
//! Every folder is a separate build with its own `pendevo.json` and random id; projects and
//! instances pin that id, never a version number. Several builds of the same version may sit
//! side by side. A scan finds the folders, recognises ones copied in by hand and records
//! `id → folder` in `<data>\builds.json`, so a renamed folder is found again.

pub mod detect;
pub mod manifest;
pub mod names;
pub mod output;
pub mod pe;
pub mod registry;
pub mod resolve;
pub mod scan;
pub mod vcruntime;

use std::path::{Path, PathBuf};

use crate::catalog::ComponentKind;

pub use manifest::{Arch, Manifest, Source, VersionSource};
pub use registry::{find_build, find_build_folder};
pub use resolve::{
    Build, PinnedBuild, describe_pin, find_by_folder, id_for_pin, list_builds, newest_build,
    resolve, version_of_pin,
};

/// The file a folder must contain to be a build of a component: the program PenDevo runs,
/// relative to the build folder.
///
/// * `kind` - the component.
pub fn main_file(kind: ComponentKind) -> &'static str {
    match kind {
        ComponentKind::Php => "php-cgi.exe",
        ComponentKind::Apache => "bin\\httpd.exe",
        ComponentKind::Nginx => "nginx.exe",
        ComponentKind::Mysql => "bin\\mysqld.exe",
        ComponentKind::Mariadb => "bin\\mariadbd.exe",
        ComponentKind::Redis => "redis-server.exe",
        ComponentKind::Postgresql => "bin\\postgres.exe",
        ComponentKind::Mongodb => "bin\\mongod.exe",
        ComponentKind::Mailpit => "mailpit.exe",
        ComponentKind::Node => "node.exe",
        ComponentKind::Bun => "bun.exe",
        ComponentKind::Composer => "composer.phar",
        ComponentKind::CaBundle => "cacert.pem",
        ComponentKind::Adminer => "adminer.php",
        ComponentKind::Cloudflared => "cloudflared.exe",
        ComponentKind::Git => "cmd\\git.exe",
        ComponentKind::Meilisearch => "meilisearch.exe",
        ComponentKind::Mongosh => "bin\\mongosh.exe",
        ComponentKind::MongodbTools => "bin\\mongodump.exe",
    }
}

/// Returns the file name of [`main_file`] without its folder, for messages
/// ("no php-cgi.exe inside").
///
/// * `kind` - the component.
pub fn main_file_name(kind: ComponentKind) -> &'static str {
    let path = main_file(kind);
    match path.rsplit_once('\\') {
        Some((_, name)) => name,
        None => path,
    }
}

/// Returns `<bin>\<component>`, the folder that holds the builds of a component.
///
/// * `bin` - `<data>\bin`.
/// * `kind` - the component.
pub fn component_folder(bin: &Path, kind: ComponentKind) -> PathBuf {
    bin.join(kind.folder_name())
}

/// Returns the PHP series of a version: "8.4" for "8.4.15".
///
/// * `version` - the version.
pub fn series(version: &str) -> String {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[0], parts[1])
    } else {
        version.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_files_and_their_names() {
        assert_eq!(main_file(ComponentKind::Mysql), "bin\\mysqld.exe");
        assert_eq!(main_file_name(ComponentKind::Mysql), "mysqld.exe");
        assert_eq!(main_file_name(ComponentKind::Php), "php-cgi.exe");
        assert_eq!(series("8.4.15"), "8.4");
    }
}
