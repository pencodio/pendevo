# PenDevo: notes for Claude Code

PenDevo is a Windows-only local dev environment (Rust + egui) by PenCodio.

Read before writing code:
1. `docs/pendevo-mvp-spec.md` - the full MVP spec. Follow "Instructions for Claude Code".
   The MVP plan (`docs/plan.md`) is closed; work after the MVP is planned and tracked in `docs/roadmap.md`.
   `docs/design-updates.md` lists design changes made after the spec; where the two differ, it wins over the spec.
2. `design/INDEX.md` - every screen, its HTML file and the Rust file that draws it.
3. `design/tokens.json` - colours, fonts and sizes; `crates/app/src/ui/theme.rs` must match it.

Rules that matter most:
- `docs/design-updates.md` wins over the spec, the spec text wins over the design HTML, and the HTML wins over a rendered picture.
- `crates/core` owns every Windows API call and process; `crates/app` only reads the Snapshot and sends Commands.
- Each UI file starts with a comment naming the design screens it draws, for example `// 1.3d, 1.3e`.
- After finishing a screen: `cargo run -p pendevo --features design-preview -- --preview <screen> --screenshot target/preview/<screen>.png`, then `powershell -ExecutionPolicy Bypass -File design/render.ps1 -Only <screen>`, compare the two images and fix layout, text and colour differences.
- Never use the APIs on the forbidden list in the spec (Process creation). Downloads only on user action, over HTTPS, with SHA-256 checks.
- At the end of each milestone, write a short summary of what was built and what is left.
