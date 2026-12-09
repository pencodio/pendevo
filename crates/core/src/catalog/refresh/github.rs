//! Release lists read from GitHub: Redis, Mailpit, Adminer, cloudflared, MongoDB Shell, Git
//! for Windows and Meilisearch.

use serde::Deserialize;

use super::{is_plain_version, major_minor};
use crate::catalog::{ArchiveKind, ComponentKind, Release, compare_versions};

/// How many releases are taken from a GitHub release list. For Bun these are the listed
/// releases; the older minor lines come as archived releases.
pub(super) const GITHUB_RELEASES: usize = 3;

/// How many Git minor lines are offered: the newest, which Git for Windows maintains, and two
/// older ones marked end of life (roadmap milestone 31).
const GIT_LINES: usize = 3;

/// What the Git for Windows `.tar.bz2` holds that PenDevo leaves out: in 2.56.1(2), the LLVM
/// and Rust compiler libraries that came into `libexec/git-core` with the build tools (about
/// 226 MB; no program of Git loads them). The HTML manual stays, so `git help <command>` opens
/// its page in the browser. Builds up to 2.55 keep everything in `mingw64`, newer ones in
/// `ucrt64`.
const GIT_SKIP: [&str; 4] = [
    "mingw64/libexec/git-core/libLLVM-*.dll",
    "ucrt64/libexec/git-core/libLLVM-*.dll",
    "mingw64/libexec/git-core/rustc_driver-*.dll",
    "ucrt64/libexec/git-core/rustc_driver-*.dll",
];

/// How many Meilisearch minor lines are offered: the newest and two older ones marked end of
/// life (roadmap milestone 18, decision 3).
const MEILISEARCH_LINES: usize = 3;

/// The Windows program attached to every Meilisearch release.
const MEILISEARCH_ASSET: &str = "meilisearch-windows-amd64.exe";

/// One release of a GitHub release list (`/repos/<owner>/<name>/releases`).
#[derive(Debug, Deserialize)]
pub(super) struct GithubRelease {
    pub(super) tag_name: String,
    #[serde(default)]
    pub(super) draft: bool,
    #[serde(default)]
    pub(super) prerelease: bool,
    #[serde(default)]
    pub(super) assets: Vec<GithubAsset>,
}

/// One file attached to a GitHub release.
#[derive(Debug, Deserialize)]
pub(super) struct GithubAsset {
    pub(super) name: String,
    pub(super) browser_download_url: String,
    pub(super) size: Option<u64>,
    /// "sha256:<hex>", published by GitHub for every asset.
    pub(super) digest: Option<String>,
}

/// Parses a GitHub release list for Redis, Mailpit, Adminer, cloudflared or MongoDB Shell: the
/// newest stable releases that have the Windows x64 download with a published SHA-256.
///
/// MongoDB Shell comes from GitHub rather than `downloads.mongodb.com/compass/mongosh.json`:
/// on 2026-12-04 that list gave a SHA-256 for the newest Windows zip (2.14.3) that the file
/// does not have, while the GitHub digest matches it. The zip is still downloaded from
/// MongoDB's own server first; both copies are the same file.
///
/// * `json` - the API answer.
/// * `kind` - which component the list is for.
///
/// Returns up to three releases; only the newest for MongoDB Shell, which PenDevo installs
/// itself.
pub fn parse_github_releases(json: &str, kind: ComponentKind) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("{kind} release list: {error}"))?;
    let limit = if kind == ComponentKind::Mongosh {
        1
    } else {
        GITHUB_RELEASES
    };
    let mut releases = Vec::new();
    for item in list {
        if item.draft || item.prerelease || releases.len() == limit {
            continue;
        }
        let mut archive = ArchiveKind::Zip;
        let mut file_name = None;
        let (version, asset_name, build) = match kind {
            ComponentKind::Redis => {
                let version = item.tag_name.clone();
                let name = format!("Redis-{version}-Windows-x64-msys2.zip");
                (version, name, "x64 msys2 (redis-windows)")
            }
            ComponentKind::Adminer => {
                // The build with every driver (MySQL and PostgreSQL) and every language.
                let version = item.tag_name.trim_start_matches('v').to_owned();
                let name = format!("adminer-{version}.php");
                archive = ArchiveKind::File;
                file_name = Some("adminer.php".to_owned());
                (version, name, "All drivers, all languages")
            }
            ComponentKind::Mailpit => (
                item.tag_name.trim_start_matches('v').to_owned(),
                "mailpit-windows-amd64.zip".to_owned(),
                "windows amd64",
            ),
            ComponentKind::Cloudflared => {
                // A single exe, saved under a name without the platform.
                archive = ArchiveKind::File;
                file_name = Some("cloudflared.exe".to_owned());
                (
                    item.tag_name.clone(),
                    "cloudflared-windows-amd64.exe".to_owned(),
                    "windows amd64",
                )
            }
            ComponentKind::Mongosh => {
                let version = item.tag_name.trim_start_matches('v').to_owned();
                if !is_plain_version(&version) {
                    continue;
                }
                let name = format!("mongosh-{version}-win32-x64.zip");
                (version, name, "win32 x64")
            }
            ComponentKind::Php
            | ComponentKind::Apache
            | ComponentKind::Nginx
            | ComponentKind::Mysql
            | ComponentKind::Mariadb
            | ComponentKind::Postgresql
            | ComponentKind::Mongodb
            | ComponentKind::Node
            | ComponentKind::Bun
            | ComponentKind::Composer
            | ComponentKind::CaBundle
            | ComponentKind::Git
            | ComponentKind::Meilisearch
            | ComponentKind::MongodbTools => {
                return Err(format!("{kind} is not refreshed from this list"));
            }
        };
        let Some(asset) = item.assets.iter().find(|asset| asset.name == asset_name) else {
            continue;
        };
        let Some(sha256) = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
        else {
            continue;
        };
        let mut urls = Vec::new();
        if kind == ComponentKind::Mongosh {
            urls.push(format!(
                "https://downloads.mongodb.com/compass/{}",
                asset.name
            ));
        }
        urls.push(asset.browser_download_url.clone());
        releases.push(Release {
            kind,
            version,
            build: build.to_owned(),
            urls,
            sha256: Some(sha256.to_ascii_lowercase()),
            sha256_source: None,
            sha1: None,
            archived: false,
            arch: Default::default(),
            size: asset.size,
            archive,
            root: None,
            skip: Vec::new(),
            file_name,
            lts: false,
            end_of_life_mark: false,
            support_until: None,
            note: None,
        });
    }
    Ok(releases)
}

/// Returns the version of a Git for Windows release tag, written the way its downloads are
/// named: "v2.56.1.windows.1" gives "2.56.1", "v2.56.1.windows.2" gives "2.56.1.2".
///
/// * `tag` - the release tag.
///
/// Returns `None` for a tag of another form, such as a release candidate.
pub fn git_version_of_tag(tag: &str) -> Option<String> {
    let rest = tag.strip_prefix('v')?;
    let (git, release) = rest.split_once(".windows.")?;
    if !is_plain_version(git)
        || release.is_empty()
        || !release.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    if release == "1" {
        Some(git.to_owned())
    } else {
        Some(format!("{git}.{release}"))
    }
}

/// Parses the GitHub release list of Git for Windows: the newest release of each of the three
/// newest minor lines that has the 64-bit `.tar.bz2` with a published SHA-256. Pre-releases
/// (release candidates and the MinGit-only security releases) are left out. The newest line is
/// listed; the two older ones are marked end of life and archived, because Git for Windows
/// maintains only its newest release.
///
/// * `json` - the API answer, newest first.
///
/// Returns the releases, newest first.
pub fn parse_git_releases(json: &str) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("Git release list: {error}"))?;
    Ok(newest_release_per_line(
        list,
        GIT_LINES,
        git_version_of_tag,
        git_release,
    ))
}

/// Picks from a GitHub release list the newest release of each of the newest minor lines, for
/// components whose source maintains only its newest line (Git for Windows, Meilisearch).
/// Drafts and pre-releases are left out, and so are releases without a usable download. The
/// newest line is listed; the older ones are marked end of life and archived.
///
/// * `list` - the GitHub releases, in the API's order.
/// * `lines` - how many minor lines to offer.
/// * `version_of_tag` - reads the version from a release tag; `None` skips the release.
/// * `release_of` - builds the catalog entry of a release and its version; `None` when it
///   has no download with a published SHA-256.
///
/// Returns the releases, newest first.
fn newest_release_per_line(
    list: Vec<GithubRelease>,
    lines: usize,
    version_of_tag: fn(&str) -> Option<String>,
    release_of: fn(&GithubRelease, &str) -> Option<Release>,
) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for item in list {
        if item.draft || item.prerelease {
            continue;
        }
        let Some(version) = version_of_tag(&item.tag_name) else {
            continue;
        };
        let Some(line) = major_minor(&version) else {
            continue;
        };
        if let Some(known) = releases
            .iter_mut()
            .find(|known| major_minor(&known.version) == Some(line))
        {
            // GitHub lists by date, so a fix release of an older line can come later in the
            // list than a newer one; the highest version of the line wins.
            if compare_versions(&version, &known.version) != std::cmp::Ordering::Greater {
                continue;
            }
            if let Some(release) = release_of(&item, &version) {
                *known = release;
            }
            continue;
        }
        if let Some(release) = release_of(&item, &version) {
            releases.push(release);
        }
    }
    releases.sort_by(|first, second| compare_versions(&second.version, &first.version));
    releases.truncate(lines);
    for (index, release) in releases.iter_mut().enumerate() {
        let older_line = index > 0;
        release.end_of_life_mark = older_line;
        release.archived = older_line;
    }
    releases
}

/// Builds the catalog entry of one Git for Windows release from its 64-bit `.tar.bz2`.
///
/// * `item` - the GitHub release.
/// * `version` - its version, from [`git_version_of_tag`].
///
/// Returns the release, or `None` when it has no such file with a SHA-256.
fn git_release(item: &GithubRelease, version: &str) -> Option<Release> {
    let asset_name = format!("Git-{version}-64-bit.tar.bz2");
    let asset = item.assets.iter().find(|asset| asset.name == asset_name)?;
    let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    Some(Release {
        kind: ComponentKind::Git,
        version: version.to_owned(),
        build: "64-bit".to_owned(),
        urls: vec![asset.browser_download_url.clone()],
        sha256: Some(sha256.to_ascii_lowercase()),
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: asset.size,
        archive: ArchiveKind::TarBz2,
        root: None,
        skip: git_skip(),
        file_name: None,
        lts: false,
        end_of_life_mark: false,
        support_until: None,
        note: None,
    })
}

/// Returns what PenDevo leaves out of a Git for Windows `.tar.bz2`, for [`Release::skip`].
pub fn git_skip() -> Vec<String> {
    GIT_SKIP.iter().map(|path| (*path).to_owned()).collect()
}

/// Returns the version of a Meilisearch release tag: "v1.59.0" gives "1.59.0".
///
/// * `tag` - the release tag.
///
/// Returns `None` for a tag of another form, such as "v1.60.0-rc.1".
pub fn meilisearch_version_of_tag(tag: &str) -> Option<String> {
    let version = tag.strip_prefix('v')?;
    if is_plain_version(version) {
        Some(version.to_owned())
    } else {
        None
    }
}

/// Parses the GitHub release list of Meilisearch: the newest release of each of the three
/// newest minor lines ("1.59") that has the Windows program with a published SHA-256. The
/// newest line is listed; the two older ones are marked end of life and archived, because
/// Meilisearch fixes only its newest release (roadmap milestone 18, decision 3).
///
/// * `json` - the API answer.
///
/// Returns the releases, newest first.
pub fn parse_meilisearch_releases(json: &str) -> Result<Vec<Release>, String> {
    let list: Vec<GithubRelease> =
        serde_json::from_str(json).map_err(|error| format!("Meilisearch release list: {error}"))?;
    Ok(newest_release_per_line(
        list,
        MEILISEARCH_LINES,
        meilisearch_version_of_tag,
        meilisearch_release,
    ))
}

/// Builds the catalog entry of one Meilisearch release from its Windows program, which is
/// installed as `meilisearch.exe` in `<data>\bin\meilisearch\meilisearch-<version>`.
///
/// * `item` - the GitHub release.
/// * `version` - its version, from [`meilisearch_version_of_tag`].
///
/// Returns the release, or `None` when it has no such file with a SHA-256.
fn meilisearch_release(item: &GithubRelease, version: &str) -> Option<Release> {
    let asset = item
        .assets
        .iter()
        .find(|asset| asset.name == MEILISEARCH_ASSET)?;
    let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    Some(Release {
        kind: ComponentKind::Meilisearch,
        version: version.to_owned(),
        build: "windows amd64".to_owned(),
        urls: vec![asset.browser_download_url.clone()],
        sha256: Some(sha256.to_ascii_lowercase()),
        sha256_source: None,
        sha1: None,
        archived: false,
        arch: Default::default(),
        size: asset.size,
        archive: ArchiveKind::File,
        root: None,
        skip: Vec::new(),
        file_name: Some("meilisearch.exe".to_owned()),
        lts: false,
        end_of_life_mark: false,
        support_until: None,
        note: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::validate;

    #[test]
    fn github_lists_skip_prereleases_and_assets_without_a_digest() {
        let sample = r#"[
          {"tag_name": "v1.35.0-beta", "prerelease": true, "assets": []},
          {"tag_name": "v1.34.0", "assets": [
            {"name": "mailpit-windows-amd64.zip", "browser_download_url": "https://github.com/axllent/mailpit/releases/download/v1.34.0/mailpit-windows-amd64.zip", "size": 100, "digest": "sha256:8f080d41374bf22686606374a0a483c8563c1bf29ae078179792392ff8c911d7"},
            {"name": "mailpit-linux-amd64.tar.gz", "browser_download_url": "https://example.org/x", "digest": "sha256:00"}]},
          {"tag_name": "v1.33.0", "assets": [
            {"name": "mailpit-windows-amd64.zip", "browser_download_url": "https://github.com/x.zip"}]}
        ]"#;
        let releases = parse_github_releases(sample, ComponentKind::Mailpit).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].version, "1.34.0");
        assert_eq!(releases[0].size, Some(100));
    }

    #[test]
    fn github_asset_names_follow_each_project() {
        let redis = r#"[{"tag_name": "8.12.0", "assets": [{"name": "Redis-8.12.0-Windows-x64-msys2.zip",
            "browser_download_url": "https://github.com/r.zip", "digest": "sha256:867e67057399f016ca836379cfffba4f7ba6aeb410227f85c465071235f83140"}]}]"#;
        assert_eq!(
            parse_github_releases(redis, ComponentKind::Redis).unwrap()[0].version,
            "8.12.0"
        );
        let cloudflared = r#"[{"tag_name": "2026.11.2", "assets": [
            {"name": "cloudflared-windows-386.exe", "browser_download_url": "https://github.com/c386.exe", "digest": "sha256:272154d4b8a83a2a9bd55502ab27e721838c42772396751eb5a5fc4739c9f23a"},
            {"name": "cloudflared-windows-amd64.exe", "browser_download_url": "https://github.com/c.exe", "size": 55470800, "digest": "sha256:555b46c85582461d189cac30d14ad05480d612613801be9f110b8ce08c5b2113"}]}]"#;
        let found = parse_github_releases(cloudflared, ComponentKind::Cloudflared).unwrap();
        assert_eq!(found[0].version, "2026.11.2");
        assert_eq!(found[0].urls, vec!["https://github.com/c.exe".to_owned()]);
        assert_eq!(found[0].archive, ArchiveKind::File);
        assert_eq!(found[0].file_name.as_deref(), Some("cloudflared.exe"));
    }

    /// The newest stable MongoDB Shell from GitHub, downloaded from MongoDB's server first and
    /// GitHub second, checked against GitHub's digest.
    #[test]
    fn mongosh_takes_only_the_newest_github_release() {
        let sample = r#"[
          {"tag_name": "v2.15.0-beta.0", "prerelease": true, "assets": []},
          {"tag_name": "v2.14.3", "assets": [
            {"name": "mongosh-2.14.3-win32-x64.zip", "size": 63471516,
             "browser_download_url": "https://github.com/mongodb-js/mongosh/releases/download/v2.14.3/mongosh-2.14.3-win32-x64.zip",
             "digest": "sha256:f45e7dd80269c436300e6c8501c13a3f482d8dca47dc2c363c083c939120bcf0"},
            {"name": "mongosh-2.14.3-win32-x64.zip.sig", "size": 833,
             "browser_download_url": "https://github.com/mongodb-js/mongosh/releases/download/v2.14.3/mongosh-2.14.3-win32-x64.zip.sig",
             "digest": "sha256:2bab1a29706127e6db798611676388b4ce6ae718f35c0a6573f383cd4783ccef"}]},
          {"tag_name": "v2.14.2", "assets": [
            {"name": "mongosh-2.14.2-win32-x64.zip", "size": 63452225,
             "browser_download_url": "https://github.com/mongodb-js/mongosh/releases/download/v2.14.2/mongosh-2.14.2-win32-x64.zip",
             "digest": "sha256:93072fa3466fdd309c3e40ec0b1e8b805a90ef7e455868320117b3d2c756a4bc"}]}
        ]"#;
        let releases = parse_github_releases(sample, ComponentKind::Mongosh).unwrap();
        assert_eq!(releases.len(), 1);
        let shell = &releases[0];
        assert_eq!(shell.version, "2.14.3");
        assert_eq!(
            shell.urls,
            vec![
                "https://downloads.mongodb.com/compass/mongosh-2.14.3-win32-x64.zip",
                "https://github.com/mongodb-js/mongosh/releases/download/v2.14.3/mongosh-2.14.3-win32-x64.zip",
            ]
        );
        assert_eq!(
            shell.sha256.as_deref(),
            Some("f45e7dd80269c436300e6c8501c13a3f482d8dca47dc2c363c083c939120bcf0")
        );
        assert_eq!(shell.size, Some(63_471_516));
        assert_eq!(validate(shell), Ok(()));
    }

    /// A trimmed copy of the git-for-windows/git release list of 2026-12-04: a release
    /// candidate, two Windows releases of 2.56.1, MinGit-only security releases (pre-releases
    /// without the full build), a release whose file has no digest, and four minor lines.
    const GIT_SAMPLE: &str = r#"[
      {"tag_name": "v2.98.0-rc0.windows.1", "prerelease": true, "draft": false, "assets": [
        {"name": "Git-2.98.0-rc0-64-bit.tar.bz2", "size": 207805291,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.98.0-rc0.windows.1/Git-2.98.0-rc0-64-bit.tar.bz2",
         "digest": "sha256:135661f0c96a622a25c598fc18b678422525d1908ecedd690eabafeaf18c1192"}]},
      {"tag_name": "v2.56.1.windows.2", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.56.1.2-64-bit.exe", "size": 1, "browser_download_url": "https://github.com/x/Git-2.56.1.2-64-bit.exe", "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"},
        {"name": "Git-2.56.1.2-64-bit.tar.bz2", "size": 207515373,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/Git-2.56.1.2-64-bit.tar.bz2",
         "digest": "sha256:72AF905D9B890C0D3F9D5107DAD790CC9A6218D9FD66514556CB790E5EA91875"}]},
      {"tag_name": "v2.56.1.windows.1", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.56.1-64-bit.tar.bz2", "size": 124091126,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.1/Git-2.56.1-64-bit.tar.bz2",
         "digest": "sha256:d7d89e69855f00e73d957b513c49538a420c465c84b9d212cf1add400eecdf54"}]},
      {"tag_name": "v2.55.0.windows.5", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.55.0.5-64-bit.tar.bz2", "size": 117482532,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.55.0.windows.5/Git-2.55.0.5-64-bit.tar.bz2",
         "digest": "sha256:58fdf5679db11901697d2257cd076c8cdc49d64fe641b3e64ad158f1c5bf9b8d"}]},
      {"tag_name": "v2.53.0.windows.4", "prerelease": true, "draft": false, "assets": [
        {"name": "MinGit-2.53.0.4-64-bit.zip", "size": 1, "browser_download_url": "https://github.com/x/MinGit-2.53.0.4-64-bit.zip", "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222"}]},
      {"tag_name": "v2.55.0.windows.4", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.55.0.4-64-bit.tar.bz2", "size": 122177105,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.55.0.windows.4/Git-2.55.0.4-64-bit.tar.bz2",
         "digest": "sha256:5c22d52d59bc5d46a47ef5bd3d071723ee014eed219fb6337444acd0dcb8b910"}]},
      {"tag_name": "v2.54.0.windows.3", "prerelease": true, "draft": false, "assets": []},
      {"tag_name": "v2.54.1.windows.1", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.54.1-64-bit.tar.bz2", "size": 116824890,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.54.1.windows.1/Git-2.54.1-64-bit.tar.bz2"}]},
      {"tag_name": "v2.54.0.windows.1", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.54.0-64-bit.tar.bz2", "size": 116824890,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.54.0.windows.1/Git-2.54.0-64-bit.tar.bz2",
         "digest": "sha256:e1819cee60d09793dde322cdb1170e03663c41cd9265cf45246219fc5e6aeecd"}]},
      {"tag_name": "v2.53.0.windows.3", "prerelease": false, "draft": false, "assets": [
        {"name": "Git-2.53.0.3-64-bit.tar.bz2", "size": 120938800,
         "browser_download_url": "https://github.com/git-for-windows/git/releases/download/v2.53.0.windows.3/Git-2.53.0.3-64-bit.tar.bz2",
         "digest": "sha256:1661f02e85a7901ad7920e2a358ee3772ed9066b00d8590bf2d9046ef10aa8b2"}]}
    ]"#;

    #[test]
    fn git_tags_become_the_versions_of_the_download_names() {
        assert_eq!(
            git_version_of_tag("v2.56.1.windows.1").as_deref(),
            Some("2.56.1")
        );
        assert_eq!(
            git_version_of_tag("v2.56.1.windows.2").as_deref(),
            Some("2.56.1.2")
        );
        assert_eq!(git_version_of_tag("v2.98.0-rc0.windows.1"), None);
        assert_eq!(git_version_of_tag("untagged-8231769e9b878a01c378"), None);
        assert_eq!(git_version_of_tag("v2.56.1.windows."), None);
    }

    #[test]
    fn git_offers_the_newest_release_of_three_lines_and_marks_the_older_two() {
        let releases = parse_git_releases(GIT_SAMPLE).unwrap();
        let versions: Vec<&str> = releases
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        // 2.54.1 has no digest, so 2.54.0 stands for its line; 2.53 is a fourth line.
        assert_eq!(versions, ["2.56.1.2", "2.55.0.5", "2.54.0"]);
        let newest = &releases[0];
        assert!(!newest.end_of_life_mark && !newest.archived);
        assert_eq!(
            newest.sha256.as_deref(),
            Some("72af905d9b890c0d3f9d5107dad790cc9a6218d9fd66514556cb790e5ea91875")
        );
        assert_eq!(newest.archive, ArchiveKind::TarBz2);
        assert_eq!(newest.size, Some(207_515_373));
        assert_eq!(newest.skip, git_skip());
        assert!(newest.urls[0].ends_with("/v2.56.1.windows.2/Git-2.56.1.2-64-bit.tar.bz2"));
        for older in &releases[1..] {
            assert!(
                older.end_of_life_mark && older.archived,
                "{}",
                older.version
            );
        }
        for release in &releases {
            assert_eq!(release.kind, ComponentKind::Git);
            assert!(validate(release).is_ok(), "{}", release.version);
        }
        assert!(parse_git_releases("{}").is_err());
    }

    /// A trimmed copy of the meilisearch/meilisearch release list of 2026-12-04 (in the API's
    /// order, so 1.55.1 comes after 1.56.1), with a release candidate, a draft, a release
    /// without the Windows program and one whose program has no digest added.
    const MEILISEARCH_SAMPLE: &str = r#"[
      {"tag_name": "v1.60.0-rc.0", "prerelease": true, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-windows-amd64.exe", "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"}]},
      {"tag_name": "v1.60.0", "prerelease": false, "draft": true, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-windows-amd64.exe", "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222"}]},
      {"tag_name": "v1.59.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-linux-amd64", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-linux-amd64", "digest": "sha256:3333333333333333333333333333333333333333333333333333333333333333"},
        {"name": "meilisearch-windows-amd64.exe", "size": 353376768,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.59.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:3CB7767A8BD6CFC83270FE7F01ABDBC0159CAC5E1ADA6446AA2E9D51A3B54868"}]},
      {"tag_name": "v1.58.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-windows-amd64.exe"}]},
      {"tag_name": "v1.58.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353333248,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.58.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:9199197db4a260ca079296de89364a1e2e725703dcefc44340c36f62d3bcf8fe"}]},
      {"tag_name": "v1.57.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-linux-amd64", "size": 1, "browser_download_url": "https://github.com/x/meilisearch-linux-amd64", "digest": "sha256:4444444444444444444444444444444444444444444444444444444444444444"}]},
      {"tag_name": "v1.57.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353078784,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.57.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:032cd009e73a16ff77bbbf1fc911a03d6f8672f57e02d8a43310c63732bf6888"}]},
      {"tag_name": "v1.56.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353019904,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.56.1/meilisearch-windows-amd64.exe",
         "digest": "sha256:ac6d2506cafe862c93a6add533e125a19852339ec21303413120bde84aad3a48"}]},
      {"tag_name": "v1.55.1", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 352871424,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.55.1/meilisearch-windows-amd64.exe",
         "digest": "sha256:5e1d2937c4d959e57910526ae6fd5b5204f72b8b4578fc49f0cbda1ea7e7c567"}]},
      {"tag_name": "v1.56.0", "prerelease": false, "draft": false, "assets": [
        {"name": "meilisearch-windows-amd64.exe", "size": 353011200,
         "browser_download_url": "https://github.com/meilisearch/meilisearch/releases/download/v1.56.0/meilisearch-windows-amd64.exe",
         "digest": "sha256:916591c45ca5be5eeb6981f68d987032f90a557a182fc7bdfdb011b869b90578"}]},
      {"tag_name": "prototype-beta-1", "prerelease": false, "draft": false, "assets": []}
    ]"#;

    #[test]
    fn meilisearch_tags_become_plain_versions() {
        assert_eq!(
            meilisearch_version_of_tag("v1.59.0").as_deref(),
            Some("1.59.0")
        );
        assert_eq!(meilisearch_version_of_tag("v1.60.0-rc.0"), None);
        assert_eq!(meilisearch_version_of_tag("prototype-beta-1"), None);
        assert_eq!(meilisearch_version_of_tag("1.59.0"), None);
    }

    #[test]
    fn meilisearch_offers_the_newest_release_of_three_lines_and_marks_the_older_two() {
        let releases = parse_meilisearch_releases(MEILISEARCH_SAMPLE).unwrap();
        let versions: Vec<&str> = releases
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        // 1.58.1 has no digest and 1.57.1 no Windows program, so 1.58.0 and 1.57.0 stand for
        // their lines; 1.56 is a fourth line.
        assert_eq!(versions, ["1.59.0", "1.58.0", "1.57.0"]);
        let newest = &releases[0];
        assert!(!newest.end_of_life_mark && !newest.archived);
        assert_eq!(
            newest.sha256.as_deref(),
            Some("3cb7767a8bd6cfc83270fe7f01abdbc0159cac5e1ada6446aa2e9d51a3b54868")
        );
        assert_eq!(newest.archive, ArchiveKind::File);
        assert_eq!(newest.file_name.as_deref(), Some("meilisearch.exe"));
        assert_eq!(newest.size, Some(353_376_768));
        assert!(newest.urls[0].ends_with("/v1.59.0/meilisearch-windows-amd64.exe"));
        for older in &releases[1..] {
            assert!(
                older.end_of_life_mark && older.archived,
                "{}",
                older.version
            );
        }
        for release in &releases {
            assert_eq!(release.kind, ComponentKind::Meilisearch);
            assert!(validate(release).is_ok(), "{}", release.version);
        }
        assert!(parse_meilisearch_releases("{}").is_err());
    }

    #[test]
    fn a_fix_release_listed_after_a_newer_line_still_wins_its_line() {
        // In the API's order 1.55.1 comes after 1.56.1 and before 1.56.0.
        let list: Vec<GithubRelease> = serde_json::from_str(MEILISEARCH_SAMPLE).unwrap();
        let releases =
            newest_release_per_line(list, 5, meilisearch_version_of_tag, meilisearch_release);
        let versions: Vec<&str> = releases
            .iter()
            .map(|release| release.version.as_str())
            .collect();
        assert_eq!(versions, ["1.59.0", "1.58.0", "1.57.0", "1.56.1", "1.55.1"]);
        let end_of_life: Vec<bool> = releases
            .iter()
            .map(|release| release.end_of_life_mark)
            .collect();
        assert_eq!(end_of_life, [false, true, true, true, true]);
    }
}
