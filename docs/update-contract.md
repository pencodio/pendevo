# The update contract

A PenDevo that is already installed updates itself with its own code, and that code never
changes. A copy of PenDevo 0.1.0 left on a PC for three years must still find, check and install
the newest release. So every release, now and later, must look the way the oldest PenDevo still in
use expects. These seven rules are that contract (roadmap milestone 36, item a).

Whoever changes the release workflow, `scripts/make-release.ps1`, the update code
(`crates/core/src/update/`) or any file in the data folder: read this first.

`scripts/check-update-contract.ps1` checks rules 1 to 5 on every release before anything is
uploaded (`make-release.ps1` runs it, and the release workflow stops when it fails).
`scripts/test-update-contract.ps1` tests that check with broken zips and manifests. Rules 6 and 7
are kept by tests: the saved samples in `crates/core/tests/samples/release-0.1/`
(`release_samples` in `crates/core/tests/all`) and the real update from the oldest kept build
(`real_update`, run before a release when something it covers changed: see "When the self-update
test runs" in `docs/releasing.md`).

## The rules

### 1. The repository stays `pencodio/pendevo`

Old versions ask `https://api.github.com/repos/pencodio/pendevo/releases/latest` and accept only
files under `https://github.com/pencodio/pendevo/releases/download/`. Both addresses are built
into the exe.

If broken (the repository is renamed, moved to another owner or made private): old versions never
see a new release, or refuse it with "not in the PenDevo repository". GitHub's redirect after a
rename does not help, because the download address check fails.

### 2. Tags read `vMAJOR.MINOR.PATCH`, and a release for users is published as the latest

The tag is `v` and three numbers, for example `v0.2.0`. Old versions read the version from the
tag of the release GitHub calls the latest. Drafts and pre-releases are never offered.

If broken (`v0.2`, `0.2.0`, `release-2027`): every old version's check fails with "no version
PenDevo can read", every day, until a release with a good tag is the latest again. A version that
is published but not marked as the latest is never seen.

### 3. Every release has `pendevo-manifest.json` with `version`, `file`, `size` and `sha256`

`version` is the tag without `v`, `file` is the zip's name (rule 4), `size` its size in bytes
(a number) and `sha256` its SHA-256 as 64 hex characters. Fields may be added; these four are
never renamed, dropped or given another type.

If broken: old versions say the release "cannot be installed" (missing or renamed field, wrong
version, wrong file name), or delete the download because its size or SHA-256 does not match.

### 4. The zip is `pendevo-<version>-windows-x64.zip`

It is an asset of the same release as the manifest, and its size on GitHub is the manifest's
`size`.

If broken: old versions say the release "has no pendevo-<version>-windows-x64.zip" and stop.

### 5. PenDevo is two files at the top of the zip: `pendevo.exe` and `pendevo-cli.exe`

An old updater takes exactly these two names from the top of the zip (not from a folder inside
it) and copies nothing else. Documents may come along (`OFL.txt`, `LICENSE`), but nothing
PenDevo needs to run may be outside the two exes: no DLL, no assets folder, no config file.

If broken: a zip without one of the two exes (or with them in a folder) cannot be installed. A new
version that needs another file starts without it after an update; when it fails to start, every
old version goes back to itself after each try, and users are stuck.

### 6. The new version keeps the restart hand-over an old one expects

During an update the old version (see `update/restart.rs`):
- writes `<data>\update\pending.json` (`from`, `to`, `app_dir`, `state`, `launches`,
  `watcher_pid`, `app_pid`, `resume`), renames its files to `pendevo.exe.old` and
  `pendevo-cli.exe.old` and puts the new ones in their place;
- starts the new `pendevo.exe` and waits up to 120 seconds for it to set `state` to `loaded`
  in `pending.json`; when the new one ends first or takes longer, it puts the `.old` files back,
  writes `<data>\update\rolled-back.json` and starts itself again;
- the old `pendevo` command waits for the new app on the command pipe, and counts exit code 75
  as "handed over to another PenDevo", not as a failed start.

The new version must: read that `pending.json` (the fields above, with these names and
values), set `state` to `loaded` once it has loaded, start again what `resume` lists, delete
the `.old` files once the old process has ended, keep the pipe name and the `Hello` answer an
old command reads, and keep exit code 75.

If broken: the old version thinks the new one did not start and goes back every time (users stay
on the old version), or the update works but leaves projects stopped and `.old` files behind,
or the old command reports a failure for an update that worked.

### 7. A new version reads a data folder left by any older one

`settings.json`, `projects\<name>\project.json`, `instances.json`, `builds.json`,
`catalog.cache.json`, `update-check.json` and the rest of `<data>` as any older version wrote
them. A new field gets a default (`#[serde(default)]`); a field is never renamed or dropped
without still reading the old name; a changed meaning gets a new `schema` number and code that
converts the old one when it loads. The data folder is never moved.

If broken: after an update, projects drop out of the list (a project file that does not load is
set aside), settings and instances fall back to defaults, or PenDevo does not start at all.

## When a rule must break: a bridge release

Old versions always install the release GitHub calls the latest, by the old rules. So a release
that breaks a rule cannot reach them directly. Instead:

1. Publish a **bridge release** that keeps every old rule and already knows the new way (it can
   read the new place, layout or format). Add its code to the update tests, and keep it as the
   oldest kept build in `real_update` from then on.
2. Make sure every old version lands on the bridge before it meets the change:
   - for a change of place (rule 1), the bridge stays the latest release in
     `pencodio/pendevo` for good, and new releases are published in the new place;
   - for a change inside the releases (rules 2 to 5), every later release still carries the old
     shape as well (fields and files may be added, so the old manifest, zip name and two exes can
     stay next to the new ones), and the exes in it can fetch whatever else they need;
   - for rules 6 and 7, the new version keeps reading the old hand-over and the old data, so a
     bridge is not needed: convert, never drop.
3. Write the change and its bridge release in this file, under the rule it changes.

Only the owner decides to break a rule.
