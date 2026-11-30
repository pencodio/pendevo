# PenDevo MVP implementation plan

Tracks progress through the milestones in `docs/pendevo-mvp-spec.md` ("Instructions for Claude Code").
Milestones are done in order; the next one starts only when the current one meets its "done when" check.
After every change: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

| # | Milestone | Status |
|---|---|---|
| 1 | Workspace, `platform::windows` (Job Object, `CreateProcessW` wrapper), `fakesvc` | ✅ Done (2026-11-30) |
| 2 | Service state machine and supervisor | ⏳ Next |
| 3 | Catalog and installer (download, verify SHA-256, unzip) | |
| 4 | Project model, database instances, databases, users, ports, config generation | |
| 5 | Real services: PHP with Apache or Nginx, MySQL, Redis, Mailpit, Node/Bun, Web proxy, project commands, logs | |
| 6 | Project templates | |
| 7 | egui UI (every screen 1.1–4.1) | |
| 8 | Crash safety and orphan recovery | |
| 9 | Release hardening | |

## Milestone 1: workspace and Windows process primitives

**Built**
- Workspace with `crates/core` (`pendevo-core`), `crates/app` (`pendevo`, builds `pendevo.exe`) and `crates/fakesvc`.
- `rust-toolchain.toml` pins Rust 1.100.1; `.cargo/config.toml` links the C runtime statically and uses `rust-lld`; `panic = "abort"` in the dev and release profiles.
- Workspace lints: no `unwrap`, `expect` or `panic` outside tests; `unsafe` is allowed only in `platform::windows`.
- `platform::windows`: `Job` (kill on close, no breakaway, non-inheritable handle), `spawn` (`CreateProcessW` with `JOB_LIST` and `HANDLE_LIST`, output appended straight to a log file, explicit environment block, `CREATE_NO_WINDOW` or `CREATE_NEW_CONSOLE`), `ChildProcess::wait`, `process_is_running`, `disable_crash_dialog`; argument quoting by the Microsoft C runtime rules; a `Raw` command line for `cmd.exe /D /S /C`.
- `fakesvc`: `--listen`, `--exit-after`/`--code`, `--crash-on-start`, `--children`, `--pid-file`, `--print`/`--print-forever`/`--interval`, `--print-env`, `--echo-args`, `--supervise`.
- Tests: 5 unit tests (quoting, environment block), 12 integration tests with `fakesvc`, 1 forbidden-API check.

**Done when**
- ✅ Grandchildren die on stop: `grandchildren_die_when_the_job_is_terminated`, `grandchildren_die_when_the_job_handle_closes`.
- ✅ Killing the test runner leaves no child process: `killing_the_supervisor_leaves_no_child` (also shows the job handle is not inherited).

**Measured** (20-thread dev machine, Rust 1.100.1, MSVC 14.52)

| What | Spec estimate | Measured |
|---|---|---|
| `pendevo.exe` release (empty window, no fonts yet) | 10–16 MB | 10.7 MB (11,182,592 bytes) |
| Debug build, first time | 1.5–3 min | 1 min 30 s |
| Debug build after changing one app file | 5–15 s | about 2 s |
| Release build, first time | 4–8 min | 1 min 10 s |

**Wrong or unclear in the spec**
- `conhost.exe`: Windows starts a hidden console host for every console program started with `CREATE_NO_WINDOW`, and it joins the job. Process counts in a job include it.
- `rust-toolchain.toml` cannot name a host triple in `channel`. On a machine whose default toolchain is GNU, the repository folder needs `rustup override set 1.100.1-x86_64-pc-windows-msvc`. CI (`windows-latest`) is MSVC by default.
- `eframe` 0.37 replaced `App::update(ctx)` with `App::ui(ui)`; the font setup sample in the spec needs checking against the pinned API in milestone 7.
- `fakesvc --ignore-term` (ignore a stop request for N ms) is not built yet: milestone 1 only kills through the job. It comes with graceful stop in milestone 2.
