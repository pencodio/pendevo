# design/

Design reference for PenDevo. Read with the spec (`docs/pendevo-mvp-spec.md`).

- `screens/` - one standalone HTML file per screen, named by screen number (`1.3d-project-logs.html`). Fonts load from `../../assets/fonts/`, so the files render correctly offline once the fonts are in the repository.
- `INDEX.md` - every screen with its size and the Rust file that draws it.
- `tokens.json` - colours, fonts, radii and sizes; `crates/app/src/ui/theme.rs` must match it.
- `render.ps1` - renders `screens/` to `png/` with Microsoft Edge in headless mode (`-Only 1.3d` for one screen). `png/` is not committed.

**When they disagree:** `docs/design-updates-vi.md` wins, then the spec text, then the HTML (exact strings, colours, sizes), then the picture (overall layout).

**Checking a screen:** build with `--features design-preview`, run `pendevo.exe --preview 1.3d --screenshot target\preview\1.3d.png`, render the design with `design\render.ps1 -Only 1.3d`, and compare the two images side by side. Fix differences in layout, text and colour; fonts may anti-alias slightly differently.

The sample data in the screens (10 projects, shop-next crashed, shop-api with six processes, MySQL 8.4 and 8.0, Redis) is the same data as `crates/app/src/dev/fixtures.rs`.
