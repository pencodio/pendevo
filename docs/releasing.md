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
