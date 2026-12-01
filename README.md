# PenDevo

A local dev environment for Windows: PHP, Apache, Nginx, MySQL, Redis, Mailpit, Node.js and Bun,
each project on its own versions and ports. Rust core, egui UI, one `pendevo.exe`.

- Spec: [docs/pendevo-mvp-spec.md](docs/pendevo-mvp-spec.md)
- Progress: [docs/plan.md](docs/plan.md)
- Design screens: [design/INDEX.md](design/INDEX.md)

## Building

Needs Windows 10/11 x64, Rust (the toolchain is pinned in `rust-toolchain.toml`) and Visual Studio
Build Tools with "MSVC C++ x64/x86 build tools" and a Windows 11 SDK.

If your default Rust toolchain is not the MSVC one, pin it for this folder once:

```
rustup toolchain install 1.100.1-x86_64-pc-windows-msvc --profile minimal --component rustfmt,clippy
rustup override set 1.100.1-x86_64-pc-windows-msvc
```

Then:

```
cargo build -p pendevo                  # debug build
cargo build --release --locked -p pendevo
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Size and build time

Measured on a 20-thread machine, at milestone 1 (empty window, no fonts yet) and at milestone 7 (every screen, fonts and icons embedded):

| What | Milestone 1 | Milestone 7 |
| --- | --- | --- |
| `pendevo.exe` (release, stripped) | 10.7 MB | 17.4 MB |
| Debug build, first time | 1 min 30 s | 1 min 48 s |
| Debug build after changing one app file | about 2 s | about 3 s |
| Release build, first time | 1 min 10 s | 1 min 27 s |
| Release build after changing one app file | | 27 s |
