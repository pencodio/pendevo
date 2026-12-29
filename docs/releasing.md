# Making a release

How a PenDevo release is made (roadmap milestone 27). Releases are built only by GitHub Actions
(`.github/workflows/release.yml`); nothing is built or uploaded from a PC. Each release carries:

- `pendevo-<version>-windows-x64.zip`: `pendevo.exe`, `pendevo-cli.exe`, `OFL.txt` (and `LICENSE`
  when there is one);
- `pendevo-manifest.json`: version, zip file name, size and SHA-256. PenDevo's self-update reads it
  and installs a downloaded zip only when its size and SHA-256 match (`update::manifest` in core);
- `pendevo-<version>-windows-x64.sha256.txt`: SHA-256 of `pendevo.exe` and of the zip, for people
  who check by hand (see the README).

Every release must keep the update contract in `docs/update-contract.md`: installed PenDevo
versions update themselves with their own, never-changing code. `make-release.ps1` checks the
packed release with `scripts/check-update-contract.ps1` and stops when it breaks a rule; the
workflow first tests that check (`scripts/test-update-contract.ps1`).

Before the build the workflow checks that every link of `assets/catalog.json` and
`assets/pecl.json` still downloads, and stops the release when one does not (see
`docs/catalog-updates.md`).

The workflow has three jobs (roadmap 34.11, security review M8):
- **checks** runs `cargo audit` and `cargo deny check` (`.github/workflows/checks.yml`, rules in
  `deny.toml`); the build waits for it. The same checks run on every push to master, on pull
  requests and every Monday. A new advisory stops the release until the crate is updated, or is
  added to `ignore` in `deny.toml` with a reason.
- **build** has a read-only token and restores no cache (nothing the weekly catalog workflow
  wrote can reach the release build). It hands the release files and the release notes on as
  artifacts of the run.
- **publish** (tags only) is the one job that may write: it downloads those artifacts and makes
  the draft release with GitHub's `gh` command, without running any code from the repository.
  If a draft for the tag is already there it fails: delete the draft and re-run the job.

There is no signature (owner decision 2026-12-05): the hash comes from the same release as the
zip, so the GitHub account must be kept safe (two-factor sign-in on).

## GitHub settings (roadmap 34.12, security review M7)

Done once by the owner on github.com, before the signed manifest of 34.12 is built. They limit
who can publish something every PenDevo will install. Settings of `pencodio/pendevo` unless said
otherwise.

**Owner decision (2026-12-08):** only item 2 (immutable releases) is turned on for now; the
others are not needed yet. A published release can still be deleted, but its tag name can never
be used again, so a bad release is replaced by the next version.

1. **Two-factor sign-in.** On every account that can write to the repository (Settings ›
   Password and authentication). In the `pencodio` organization: Settings › Authentication
   security › "Require two-factor authentication for everyone".
2. **Immutable releases.** Repository Settings › General › Releases › turn on release
   immutability. A published release, its assets and its tag can then never be changed or moved.
   Drafts can still be edited, so the workflow's draft and the owner's Publish keep working; a
   mistake after Publish is fixed with a new version.
3. **A ruleset for release tags.** Settings › Rules › Rulesets › New ruleset › New tag ruleset:
   name `release tags`, enforcement **Active**, target tags matching `v*`; tick **Restrict
   updates**, **Restrict deletions** and **Block force pushes**. Leave creations allowed (the owner
   pushes the tag) and the bypass list empty.
4. **A `release` environment that waits for the owner.** Settings › Environments › New
   environment `release`:
   - **Required reviewers:** the owner (`trananhmanh89`). Leave "Prevent self-review" off: the
     owner pushes the tag and approves it.
   - Untick **Allow administrators to bypass configured protection rules**.
   - **Deployment branches and tags:** Selected branches and tags › add the tag rule `v*`.
   - No secrets yet: the signing key is added in the code step of 34.12.
   The publish job (and later the signing) runs in this environment, so nothing is published or
   signed until the owner clicks Approve on the run.
5. **Actions defaults.** Settings › Actions › General: Workflow permissions **Read repository
   contents and packages permission**; untick "Allow GitHub Actions to create and approve pull
   requests". The workflows ask for more where they need it.
6. **A narrow token on the PC.** github.com › Settings › Developer settings › Fine-grained tokens,
   the `pencodio` token (resource owner `pencodio`, only `pencodio/pendevo`): **Contents: Read and
   write** and **Metadata: Read** only. No Administration, Actions, Deployments, Environments,
   Secrets or Workflows. Without Workflows a push that changes `.github/workflows/` is refused:
   for such a push make a second token with Workflows that expires in one day, use it once, then
   delete it (or edit the workflow on github.com).

## Steps

1. Set the new version in the root `Cargo.toml` (`[workspace.package] version`), build once so
   `Cargo.lock` follows, and commit both.
2. Push the commit, then the tag for that version:
   ```
   git tag v<version>
   git push origin v<version>
   ```
   The workflow stops when the tag is not exactly `v` + the version in `Cargo.toml`.
3. The workflow runs the dependency checks, builds `pendevo` and `pendevo-cli` (`--locked`), runs
   `scripts/check-release.ps1`, packs the files with `scripts/make-release.ps1` and makes a
   **draft** release with the three files and a description listing the SHA-256s.
4. On GitHub, Releases: open the draft, check that the three files are there and that the version
   is right, write what changed at the top of the description. Leave "Set as a pre-release" off
   for a release users should get; PenDevo skips pre-releases.
5. Publish. Nothing reaches users before this step.

## When the self-update test runs

The real self-update test (`real_update`: a full update and a rollback on this PC, with builds from
`scripts/build-update-test.ps1`) runs before a release only when something it covers changed since
the last release tag (owner, 2026-12-24):

- the update code and the download: `crates/core/src/update/`, `crates/core/src/engine/updates.rs`,
  `crates/core/src/catalog/download.rs`, `crates/cli/src/update.rs`;
- how PenDevo starts and hands over: `crates/app/src/main.rs`, `crates/core/src/single_instance.rs`,
  `crates/core/src/engine/reattach.rs`, `crates/cli/src/launch.rs`, and in
  `crates/core/src/command_pipe/` the files `launcher.rs`, `client.rs`, `server.rs`, `protocol.rs`
  and `update.rs`;
- the shape of the saved data (rule 7 of `docs/update-contract.md`): a field added, renamed,
  removed or read differently in `settings.json`, `project.json`, `instances.json`, `builds.json`,
  `catalog.cache.json`, `update-check.json` or `running.json`, or a moved file or folder
  (`crates/core/src/paths.rs`);
- the packaging and the oldest version kept: `scripts/make-release.ps1`,
  `.github/workflows/release.yml`, `oldest-kept-build.txt`;
- `rust-toolchain.toml`, or a dependency in `Cargo.toml` or `Cargo.lock` (PenDevo's own version
  number does not count).

When in doubt, run it. The release report says whether it ran or was skipped, and why. The test
refuses to run while a PenDevo is open.

When it has passed, delete its builds and test folders (owner, 2026-12-29); the next run builds
them again. After a failure keep them until the cause is found:

```
powershell -ExecutionPolicy Bypass -File scripts/build-update-test.ps1 -Clean
```

The checks of `make-release.ps1` and the full suite, with the saved samples of the first
release, run for every release.

## Trying the packaging on a PC

```
powershell -ExecutionPolicy Bypass -File scripts/make-release.ps1
```

It builds the release, runs `check-release.ps1` and leaves the same files in `target\dist\` (plus
`target\release-notes.md`), exactly as the workflow does. `-SkipBuild` reuses the exes in
`target\release`; `-Tag v<version>` also checks the tag. It never uploads anything; do not upload
these files by hand.

A manual run of the workflow (Actions tab, "Run workflow") builds the same files as a workflow
artifact without making a release; "run_tests" also runs `cargo test` on CI.
