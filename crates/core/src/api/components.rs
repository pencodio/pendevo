//! Views of installed components and the release catalog: builds, version checks, missing
//! builds and PHP extensions.

use std::path::PathBuf;

use crate::catalog::{ComponentKind, Release};
use crate::project::Project;

/// Installed components and the catalog.
#[derive(Debug, Clone, Default)]
pub struct Components {
    pub installed: Vec<InstalledComponent>,
    /// Every installable release.
    pub catalog: Vec<Release>,
    /// When the version lists were last checked, Unix seconds.
    pub checked_at: Option<u64>,
    pub refreshing: bool,
    /// The Visual C++ runtimes installed in Windows, per processor, read at each scan of
    /// `bin` (Install component warns when an old build needs one that is missing).
    pub vc_runtimes: Vec<(crate::builds::vcruntime::VcRuntime, crate::builds::Arch)>,
    /// `<data>\bin`, shown in the header and opened by Open folder.
    pub bin: PathBuf,
    /// A scan of `bin` runs (Rescan).
    pub scanning: bool,
    /// How many scans of `bin` have ended since PenDevo opened, so a waiting `pendevo
    /// components rescan` sees its own end.
    pub scans: u64,
    /// Check for new versions, per source (roadmap 22.8a).
    pub check: VersionCheck,
    /// What projects, instances and the Web proxy remember of the builds they pin: the
    /// component, the build id, and the build's version and folder name. Names a build whose
    /// folder is gone ("PHP 8.4.15 missing").
    pub pinned: Vec<(ComponentKind, String, crate::builds::PinnedBuild)>,
}

/// Check for new versions, per official source (roadmap 22.8a): what the running check reads
/// and the latest result of each source checked since PenDevo opened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionCheck {
    /// Counts the checks since PenDevo opened; the running or latest check has this number.
    pub run: u64,
    /// The sources the running check reads; empty while no check runs.
    pub running: Vec<ComponentKind>,
    /// The latest result of each source checked since PenDevo opened.
    pub sources: Vec<SourceCheck>,
}

impl VersionCheck {
    /// Returns the latest result of one source, if it was checked since PenDevo opened.
    ///
    /// * `kind` - the component.
    pub fn source(&self, kind: ComponentKind) -> Option<&SourceCheck> {
        self.sources.iter().find(|source| source.kind == kind)
    }

    /// Returns how many sources of the running check are done, and how many it reads.
    pub fn progress(&self) -> (usize, usize) {
        let done = self
            .running
            .iter()
            .filter(|kind| {
                self.source(**kind)
                    .is_some_and(|source| source.state != SourceState::Checking)
            })
            .count();
        (done, self.running.len())
    }
}

/// One official source in Check for new versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCheck {
    pub kind: ComponentKind,
    /// The check this result comes from ([`VersionCheck::run`]).
    pub run: u64,
    pub state: SourceState,
}

/// Where one source of Check for new versions stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceState {
    /// It is being read.
    Checking,
    /// It was read.
    Done {
        /// Versions PenDevo did not list before, newest first.
        new_versions: Vec<String>,
        /// The newest version it lists.
        newest: Option<String>,
        /// How long reading it took.
        millis: u64,
    },
    /// It could not be read; PenDevo keeps the versions of the last check.
    Failed {
        /// What went wrong and what to do next.
        reason: String,
        /// The source could not be reached at all (see [`crate::catalog::refresh::SourceError`]).
        offline: bool,
        millis: u64,
    },
}

/// Finds the build a pin names among the installed builds: by id, or a usable build of the
/// version an older project pins.
///
/// * `installed` - the installed builds.
/// * `kind` - the component.
/// * `pin` - a build id, or a version.
pub fn find_installed<'a>(
    installed: &'a [InstalledComponent],
    kind: ComponentKind,
    pin: &str,
) -> Option<&'a InstalledComponent> {
    let by_id = installed
        .iter()
        .find(|component| component.kind == kind && component.id.as_deref() == Some(pin));
    if by_id.is_some() {
        return by_id;
    }
    // Two usable builds of that version: the first by folder name, as the dropdowns list them.
    installed
        .iter()
        .filter(|component| {
            component.kind == kind && component.is_usable() && component.version == pin
        })
        .min_by(|first, second| first.folder_name.cmp(&second.folder_name))
}

/// Lists the builds a project pins that are not in `bin` (design updates D.4).
///
/// * `installed` - the installed builds.
/// * `catalog` - the installable releases.
/// * `project` - the project.
pub fn missing_builds(
    installed: &[InstalledComponent],
    catalog: &[Release],
    project: &Project,
) -> Vec<MissingBuild> {
    let mut list = Vec::new();
    for (kind, pin) in project.components() {
        if pin.is_empty() || find_installed(installed, kind, &pin).is_some() {
            continue;
        }
        let (version, folder) = match project.pinned_builds.get(&pin) {
            Some(pinned) => (pinned.version.clone(), pinned.folder.clone()),
            None if crate::builds::resolve::is_build_id(kind, &pin) => {
                (String::new(), String::new())
            }
            None => (pin.clone(), String::new()),
        };
        let in_catalog = !version.is_empty()
            && catalog
                .iter()
                .any(|release| release.kind == kind && release.version == version);
        list.push(MissingBuild {
            kind,
            pin,
            version,
            folder,
            in_catalog,
        });
    }
    list
}

/// A build a project pins that is not in `bin` (design updates D.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingBuild {
    pub kind: ComponentKind,
    /// The pin: a build id, or a version.
    pub pin: String,
    /// The build's version; empty when it was never known.
    pub version: String,
    /// The build's folder name; empty when it was never known.
    pub folder: String,
    /// The catalog has this version, so Install can download it again.
    pub in_catalog: bool,
}

impl MissingBuild {
    /// Returns how the build is named to the user: "PHP 8.4.15", or "PHP build" when its
    /// version is not known.
    pub fn label(&self) -> String {
        if self.version.is_empty() {
            format!("{} build", self.kind.display_name())
        } else {
            format!("{} {}", self.kind.display_name(), self.version)
        }
    }
}

impl Components {
    /// Returns the installed versions of one component that projects can use, each once,
    /// newest first.
    ///
    /// * `kind` - the component.
    pub fn installed_versions(&self, kind: ComponentKind) -> Vec<String> {
        let mut list: Vec<String> = Vec::new();
        for component in self.usable_builds(kind) {
            if !list.contains(&component.version) {
                list.push(component.version.clone());
            }
        }
        list.sort_by(|first, second| crate::catalog::compare_versions(second, first));
        list
    }

    /// Returns the builds of one component that projects can use, newest version first.
    ///
    /// * `kind` - the component.
    pub fn usable_builds(&self, kind: ComponentKind) -> Vec<&InstalledComponent> {
        let mut list: Vec<&InstalledComponent> = Vec::new();
        for component in &self.installed {
            if component.kind == kind && component.is_usable() {
                list.push(component);
            }
        }
        list.sort_by(|first, second| {
            crate::catalog::compare_versions(&second.version, &first.version)
                .then_with(|| first.folder_name.cmp(&second.folder_name))
        });
        list
    }

    /// Finds the build a project or instance pins.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version from an older project.
    pub fn build(&self, kind: ComponentKind, pin: &str) -> Option<&InstalledComponent> {
        find_installed(&self.installed, kind, pin)
    }

    /// Returns the build a new project (or a project switching runtime) starts with: the one
    /// a setting names when it is there and usable, else the newest usable build.
    ///
    /// * `kind` - the component.
    /// * `setting` - the build id from Settings (or a version saved by an older PenDevo);
    ///   `None` for Newest.
    ///
    /// Returns the build, or `None` when no usable build is installed.
    pub fn default_build(
        &self,
        kind: ComponentKind,
        setting: Option<&str>,
    ) -> Option<&InstalledComponent> {
        if let Some(pin) = setting
            && let Some(build) = self.build(kind, pin)
            && build.is_usable()
        {
            return Some(build);
        }
        self.usable_builds(kind).into_iter().next()
    }

    /// Returns whether the build a pin names is there and usable.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version.
    pub fn is_installed(&self, kind: ComponentKind, pin: &str) -> bool {
        match self.build(kind, pin) {
            Some(component) => component.is_usable(),
            None => false,
        }
    }

    /// Returns the version to show for a pin: the build's version, or the pin itself when
    /// the build is missing.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id, or a version.
    pub fn version_of(&self, kind: ComponentKind, pin: &str) -> String {
        if let Some(component) = self.build(kind, pin) {
            return component.version.clone();
        }
        match self.pinned_build(kind, pin) {
            Some(pinned) if !pinned.version.is_empty() => pinned.version.clone(),
            _ => pin.to_owned(),
        }
    }

    /// Returns what is remembered of the build a pin names (version and folder name), for a
    /// build whose folder may be gone.
    ///
    /// * `kind` - the component.
    /// * `pin` - a build id.
    pub fn pinned_build(
        &self,
        kind: ComponentKind,
        pin: &str,
    ) -> Option<&crate::builds::PinnedBuild> {
        self.pinned
            .iter()
            .find(|(pinned_kind, id, _)| *pinned_kind == kind && id == pin)
            .map(|(_, _, pinned)| pinned)
    }

    /// Returns the releases of one component, newest first.
    ///
    /// * `kind` - the component.
    pub fn releases(&self, kind: ComponentKind) -> Vec<&Release> {
        let mut list: Vec<&Release> = Vec::new();
        for release in &self.catalog {
            if release.kind == kind {
                list.push(release);
            }
        }
        list.sort_by(|first, second| {
            crate::catalog::compare_versions(&second.version, &first.version)
        });
        list
    }
}

/// One build folder in `<data>\bin\<component>` (design updates B and E).
/// One extension DLL of a PHP build (`ext\php_<name>.dll`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpExtension {
    /// The name used in `php.ini` and in a project's choices ("redis").
    pub name: String,
    /// On for a project that has not changed it.
    pub on_by_default: bool,
    /// One of the PECL extensions PenDevo installs, so it can be removed from the build.
    pub pecl: bool,
}

/// A PECL extension PenDevo can install into a PHP build that does not have it yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeclOffer {
    /// The extension name ("redis").
    pub name: String,
    /// The extension version that matches the build ("6.3.0").
    pub version: String,
    /// One line on what it is.
    pub description: String,
    /// The size of the download.
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledComponent {
    pub kind: ComponentKind,
    /// The build id projects pin; `None` for a folder that cannot be used (Needs attention).
    pub id: Option<String>,
    /// The folder name, shown in mono under the version.
    pub folder_name: String,
    /// The full folder path.
    pub folder: PathBuf,
    /// The version found, or empty when unknown.
    pub version: String,
    /// The Build column: "NTS x64", "x64", or empty.
    pub build: String,
    /// Copied into `bin` by the user rather than installed ("added by hand").
    pub added_by_hand: bool,
    /// Whether it can be used, and why not.
    pub health: crate::builds::detect::Health,
    /// The version the folder name says, when it differs ("Folder name says 8.4.14").
    pub folder_name_says: Option<String>,
    /// The Xdebug version found for this PHP build, if any.
    pub xdebug: Option<String>,
    /// The extensions of a PHP build a project can turn on or off, in name order; empty for
    /// other components.
    pub php_extensions: Vec<PhpExtension>,
    /// PECL extensions PenDevo can install into this PHP build; empty for other components.
    pub pecl_offers: Vec<PeclOffer>,
    /// A Node.js build that has corepack (`corepack.cmd` in its folder); false for other
    /// components.
    pub corepack: bool,
    pub size_bytes: u64,
    /// Projects that use this build.
    pub used_by_projects: Vec<String>,
    /// Instances that use this build.
    pub used_by_instances: Vec<String>,
    /// The Web proxy runs on this Nginx build.
    pub used_by_proxy: bool,
    /// Adminer runs now on this build: the Adminer build itself, or the PHP it runs on.
    /// It does not block Remove: removing the build stops Adminer first.
    pub used_by_adminer: bool,
    /// A Terminal PATH slot points at this build. It does not block Remove: removing the build
    /// takes it off the Terminal PATH first (design updates S).
    pub on_terminal_path: bool,
}

impl InstalledComponent {
    /// Returns whether projects can use the build: recognised and runs.
    pub fn is_usable(&self) -> bool {
        self.id.is_some() && self.health == crate::builds::detect::Health::Ready
    }

    /// Returns whether anything uses the build, so Remove is greyed out.
    pub fn is_used(&self) -> bool {
        !self.used_by_projects.is_empty()
            || !self.used_by_instances.is_empty()
            || self.used_by_proxy
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::builds::detect::Health;

    /// Returns a usable build for the tests.
    fn build(id: &str, version: &str, folder_name: &str) -> InstalledComponent {
        InstalledComponent {
            kind: ComponentKind::Php,
            id: Some(id.to_owned()),
            folder_name: folder_name.to_owned(),
            folder: PathBuf::from(folder_name),
            version: version.to_owned(),
            build: "NTS x64".to_owned(),
            added_by_hand: false,
            health: Health::Ready,
            folder_name_says: None,
            xdebug: None,
            php_extensions: Vec::new(),
            pecl_offers: Vec::new(),
            corepack: false,
            size_bytes: 0,
            used_by_projects: Vec::new(),
            used_by_instances: Vec::new(),
            used_by_proxy: false,
            used_by_adminer: false,
            on_terminal_path: false,
        }
    }

    #[test]
    fn the_default_build_follows_the_setting_and_falls_back_to_the_newest() {
        let mut broken = build("php-cccccccc", "8.5.13", "php-8.5.13-broken");
        broken.health = Health::MainFileMissing;
        let components = Components {
            installed: vec![
                build("php-aaaaaaaa", "8.4.15", "php-8.4.15-nts-Win32-vs17-x64"),
                build("php-bbbbbbbb", "8.4.16", "php-8.4.16-nts-Win32-vs17-x64"),
                broken,
            ],
            ..Components::default()
        };
        let id_of = |setting: Option<&str>| {
            components
                .default_build(ComponentKind::Php, setting)
                .and_then(|found| found.id.clone())
        };
        // A build id, and a version saved by an older PenDevo.
        assert_eq!(id_of(Some("php-aaaaaaaa")).as_deref(), Some("php-aaaaaaaa"));
        assert_eq!(id_of(Some("8.4.15")).as_deref(), Some("php-aaaaaaaa"));
        // Newest, a removed build, a version no longer installed and a build that cannot run.
        assert_eq!(id_of(None).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(id_of(Some("php-dddddddd")).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(id_of(Some("8.3.28")).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(id_of(Some("php-cccccccc")).as_deref(), Some("php-bbbbbbbb"));
        assert_eq!(
            Components::default().default_build(ComponentKind::Php, Some("8.4.15")),
            None
        );
    }
}
