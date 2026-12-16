# Catalog updates

How PenDevo's data files are kept up to date (roadmap milestone 36, part d). The files are
compiled into the exe: `assets/catalog.json` (the builds PenDevo offers, with SHA-256, size and
archive root), `assets/pecl.json` (the pinned PECL builds), `assets/lifecycle.json` (end-of-life
dates) and `assets/templates.json` (the oldest Node.js each template runs on). They are updated by
the catalog tool (`crates/catalog-tool`, `pendevo-catalog-tool`), never by hand; one file can be
pinned by hand with `scripts/pin-component.ps1`.

## The catalog workflow

`.github/workflows/catalog.yml` runs every Monday at 03:17 UTC and on demand. It runs
`scripts/update-catalog.ps1`, which:

1. builds the catalog tool and runs `pendevo-catalog-tool update --drop-dead-links`: PenDevo's
   own refresh of the 14 refreshed components, the download pages of Apache, Nginx, MySQL,
   PostgreSQL and the CA bundle, older PHP from the archive, the PECL builds, the end-of-life
   dates and the template Node.js ranges, then the link check (dead links are dropped);
2. checks that only `assets/*.json` files changed;
3. runs the catalog tests: `cargo test -p pendevo-core --lib -- catalog:: templates::` and
   `cargo test -p pendevo-catalog-tool` (the parsers, with the saved pages in
   `crates/catalog-tool/samples`, and the data files);
4. runs the config tests of every catalog version (`cargo test -p pendevo-core --lib --
   for_every_catalog_version`, with `INSTA_UPDATE=unseen`): a new Apache, Nginx, MySQL, PHP or
   Redis version gets its config snapshot written in `crates/core/src/services/snapshots` or
   `crates/core/src/runtime/snapshots`, and the new snapshots go to the pull request with the data
   files. An existing snapshot that no longer matches still fails the tests: that is a config
   change, not a new version.

What happens next:

- **Data files changed and the tests pass**: the change goes to the bot branch `catalog/update`
  (one commit on top of the default branch, force-pushed each run) and a pull request
  "Catalog update" is opened, or the open one gets the new summary as its body. The summary lists
  what was added, removed and changed per file, dead links, links that could not be checked, new
  lines on the download pages (not added: PenDevo offers a new line only after a decision) and
  errors. Review it and merge by hand; nothing is merged, tagged, built or released by the
  workflow.
- **A page could not be read, the tests failed, the tool stopped or another file changed**: an
  issue labelled `catalog` is opened, or the open one gets a comment, with the problems, the run
  link and the summary; the run is marked failed. A page error never hides: the files the tool
  could still update go to the pull request too when the tests pass, and the issue says which
  page failed. Close the issue once it is fixed.
- **Nothing changed and nothing went wrong**: nothing happens.

To run it by hand: GitHub, Actions, "Catalog", "Run workflow".

### The one repository setting it needs

Settings › Actions › General › Workflow permissions: turn on **"Allow GitHub Actions to create and
approve pull requests"**. Without it the workflow pushes the branch but cannot open the pull
request. The workflow uses only the built-in `GITHUB_TOKEN`; no secret is needed. A pull
request opened with that token does not start other workflows (there are none for pull requests
today).

## Running it on a PC

```
powershell -ExecutionPolicy Bypass -File scripts/update-catalog.ps1
```

The four data files must have no changes of their own first. It changes them in place (review
with `git diff assets`), writes the summary to `target\catalog-tool\summary.md` (`-SummaryPath`
to change) and prints the result as `key=value` lines (`changed`, `changed_files`, `page_error`,
`tool_failed`, `unexpected_changes`, `tests_failed`, `summary`; `-ResultPath <file>` also
appends them to a file). Exit code: 0 nothing went wrong (whether files changed or not), 1 the tool
or the script failed, 2 a page could not be read, 3 the catalog tests failed, 4 a file other than
`assets/*.json` changed. A run takes a few minutes; it downloads every new file it pins.

The tool's single steps (`lifecycle`, `templates`, `refresh`, `fixed`, `php-archives`, `pecl`,
`links [--drop]`, `pin`) can be run on their own:

```
cargo run --release -p pendevo-catalog-tool -- --help
```

## The link check before a release

`.github/workflows/release.yml` runs `pendevo-catalog-tool links` (without `--drop`) before it
builds. When a link of `assets/catalog.json` or `assets/pecl.json` no longer downloads (HTTP
404 or 410) the release stops; run the catalog workflow (or the script on a PC), merge its pull
request and tag again. Links that answer with another error are listed as not checked and do not
stop the release, since a server may refuse for a while.
