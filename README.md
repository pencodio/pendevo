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

## Calls between projects (`*.localhost`)

Browsers resolve `<name>.localhost` on their own. Server-side code (PHP, Node, Bun, Composer, curl) asks
Windows instead, so PenDevo loads a small DNS preload into every Node process of a project (Node tab →
"Resolve *.localhost to 127.0.0.1 inside this project"). When a call still fails, the Logs tab shows a
Hint, and ··· → **Copy internal URL** gives `http://127.0.0.1:<port>`, which always works.

Checked by the test `server_side_localhost_matrix` (`cargo test -p pendevo-core --test real_services
server_side_localhost_matrix -- --ignored --nocapture`): a server listens on 127.0.0.1 only and each
client requests `http://shop-api.localhost:<port>/`.

| Client | Windows 11 (10.0.26300) | Windows 10 |
| --- | --- | --- |
| Node 24 `fetch`, `http.get`, axios, with the preload | works | not checked yet |
| Node 24 `fetch`, `http.get`, axios, without the preload | works | not checked yet |
| Bun 1.4 `fetch` and `http.get` (no preload; `--preload` and `BUN_OPTIONS` accepted) | works | not checked yet |
| PHP 7.4 to 8.6 curl (Guzzle, Laravel HTTP client, Composer) | works | not checked yet |
| PHP 7.4 to 8.6 `file_get_contents('http://…')` | works | not checked yet |
| `curl.exe` from Windows | works | not checked yet |

On this Windows 11 build the Windows resolver itself answers `shop-api.localhost` with `::1` and
`127.0.0.1`, so every client works even without the preload. Older Windows builds may not; there
the preload covers Node, and the Hint and Copy internal URL cover the rest.

## Size and build time

Measured on a 20-thread machine, at milestone 1 (empty window, no fonts yet) and at milestone 7 (every screen, fonts and icons embedded):

| What | Milestone 1 | Milestone 7 |
| --- | --- | --- |
| `pendevo.exe` (release, stripped) | 10.7 MB | 17.4 MB |
| Debug build, first time | 1 min 30 s | 1 min 48 s |
| Debug build after changing one app file | about 2 s | about 3 s |
| Release build, first time | 1 min 10 s | 1 min 27 s |
| Release build after changing one app file | | 27 s |
