# PenDevo: notes for Claude Code

PenDevo is a Windows-only local dev environment (Rust + egui) by PenCodio.

Before writing code, read the parts of these files that your change touches:
1. `docs/pendevo-mvp-spec.md` - the full MVP spec. Always read "Instructions for Claude Code" and
   "Process creation"; follow their rules, except the one to read the whole document first
   and the one to run every test after each change (`docs/roadmap.md` says which tests run when).
   Read the other sections when the change touches them.
   The MVP plan (`docs/plan.md`) is closed; work after the MVP is planned and tracked in `docs/roadmap.md`.
   `docs/design-updates.md` lists design changes made after the spec; where the two differ, it wins over the spec.
2. `design/INDEX.md` - every screen, its HTML file and the Rust file that draws it.
3. `design/tokens.json` - colours, fonts and sizes; `crates/app/src/ui/theme.rs` must match it.

Rules that matter most:
- `docs/design-updates.md` wins over the spec, the spec text wins over the design HTML, and the HTML wins over a rendered picture.
- `crates/core` owns every Windows API call and process; `crates/app` only reads the Snapshot and sends Commands.
- Each UI file starts with a comment naming the design screens it draws, for example `// 1.3d, 1.3e`.
- After finishing a screen: `scripts/build.ps1 run -p pendevo --features design-preview -- --preview <screen> --screenshot target/preview/<screen>.png`, then `powershell -ExecutionPolicy Bypass -File design/render.ps1 -Only <screen>`, compare the two images and fix layout, text and colour differences.
- Never use the APIs on the forbidden list in the spec (Process creation). Downloads only on user action, over HTTPS, with SHA-256 checks.
- Build, test and run through `scripts/build.ps1` (`powershell -ExecutionPolicy Bypass -File scripts/build.ps1 <cargo arguments>`; no arguments builds the release exes), not cargo directly; only `cargo fmt` may run directly.
- Build files are kept small by `scripts/clean-target.ps1` (target\debug 15 GB, target\release 10 GB, target\tmp 5 GB, each build in target\release-test 4 GB; never the exes or data next to them). A hook in `.claude/settings.json` runs it after every cargo build, test or run command. Any script that runs cargo must call it at its end, like `scripts/build.ps1` and `scripts/make-release.ps1` do. A script that builds into its own `--target-dir` must clean that folder itself.
- At the end of each milestone, write a short summary of what was built and what is left.
- Agents (`.claude/agents/`): `pendevo-planner` plans a milestone; `pendevo-coder` (Opus) does the hard steps and `pendevo-coder-sonnet` the routine ones; `pendevo-reviewer` reviews the Sonnet coder's commits before the step counts as done; `pendevo-docs` writes documentation; `pendevo-release` prepares a release.
