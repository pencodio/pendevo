//! What a Node.js build brings with it besides `node.exe` (roadmap 28.1): corepack ships only
//! with Node 14.19+ and 16.9+ and is gone again from Node 25 on.

use std::path::Path;

/// Returns the major and minor number of a Node.js version such as "14.21.3" or "v10.24.1".
///
/// * `version` - the version.
///
/// Returns `None` when the version does not start with two numbers.
pub fn major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.trim().trim_start_matches('v').split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor))
}

/// Returns whether an installed Node.js build has corepack: its folder holds `corepack.cmd`.
///
/// * `build` - the build folder.
pub fn has_corepack(build: &Path) -> bool {
    build.join("corepack.cmd").is_file()
}

/// Returns whether a Node.js release ships corepack, for a release that is not downloaded
/// yet: 14.19 to 14.x, 16.9 to 24.x.
///
/// * `version` - the release's version.
pub fn release_has_corepack(version: &str) -> bool {
    match major_minor(version) {
        Some((14, minor)) => minor >= 19,
        Some((16, minor)) => minor >= 9,
        Some((major, _)) => (17..=24).contains(&major),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corepack_ships_with_node_14_19_and_16_9_up_to_24() {
        for (version, expected) in [
            ("10.24.1", false),
            ("14.18.3", false),
            ("14.19.0", true),
            ("14.21.3", true),
            ("15.14.0", false),
            ("16.8.0", false),
            ("16.9.0", true),
            ("18.20.8", true),
            ("24.11.0", true),
            ("25.0.0", false),
            ("26.1.0", false),
            ("", false),
        ] {
            assert_eq!(release_has_corepack(version), expected, "{version}");
        }
    }

    #[test]
    fn versions_give_their_major_and_minor() {
        assert_eq!(major_minor("v10.24.1"), Some((10, 24)));
        assert_eq!(major_minor("22"), Some((22, 0)));
        assert_eq!(major_minor("nightly"), None);
    }
}
