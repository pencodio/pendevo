# PenDevo MVP implementation plan

Tracks progress through the milestones in `docs/pendevo-mvp-spec.md` ("Instructions for Claude Code").
Milestones are done in order; the next one starts only when the current one meets its "done when" check.
After every change: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

| # | Milestone | Status |
|---|---|---|
| 1 | Workspace, `platform::windows` (Job Object, `CreateProcessW` wrapper), `fakesvc` | ✅ Done (2026-11-30) |
| 2 | Service state machine and supervisor | ✅ Done (2026-11-30) |
| 3 | Catalog and installer (download, verify SHA-256, unzip) | ⏳ Next |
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
- `fakesvc --ignore-term` (ignore a stop request for N ms) is not built yet: milestone 1 only kills through the job. Moved to milestone 5 (see milestone 2).

## Milestone 2: service state machine and supervisor

**Built**
- `process::state`: `ServiceMachine::apply(event, now)`, the only place a state changes. Pure, no I/O; returns the `Action` for the supervisor (spawn, stop, automatic restart). States are an enum with data (`Crashed { reason, exit_code, log_tail, will_restart }`); every match on them is exhaustive. Generation counter, stop intent (`Stopping` before any kill), retry budget (3 automatic restarts per 60 s), `Illegal` for conflicting commands.
- `process::supervisor::Service`: one `Mutex`, one Job Object and one exit watcher thread (`WaitForSingleObject`) per process. Only the spawn step runs under the lock. Cleaning up an old tree, waiting for the ready port and waiting for ports to be released run outside it. Commands block until the service is Running, Stopped or Crashed, so callers run them on a worker thread. A crash kills what is left of the tree at once and attaches the last 20 log lines.
- `ports`: `Port` newtype, check by binding on 127.0.0.1, wait until ports are free.
- `power`: `Clock` trait and `SleepAwareClock`. It stops while the PC sleeps, and a resume gives a running start timeout its full length again.
- `platform::windows::open_process`: a handle to a process PenDevo did not spawn (grandchildren now, orphans in milestone 8).
- `fakesvc --listen-delay <ms>` for slow starts.
- Tests that run `fakesvc` moved from `crates/core/tests` to `crates/fakesvc/tests` (see below).

**Done when**
- ✅ Every transition unit-tested: 31 state machine tests cover each state with each command and report, stale generations, the retry budget and its window.
- ✅ Double start: `double_start_spawns_one_process` (two threads, generation stays 1).
- ✅ Stop during start: `stop_during_start_stops_and_never_runs` (also checks that Restart while Starting is rejected).
- ✅ Crash loop stops after 3: `crash_loop_stops_after_three_automatic_restarts` (4 spawns, then Crashed with exit code 3 and the log tail).
- Also covered with `fakesvc`: restart replaces the process, the old exit report is ignored, timeout kills the process, a busy port fails the start and names the port, a port still held after the kill, grandchildren die on stop, a missing program, a service without a port, a resume resets the start timeout.

**Tests:** 40 unit tests in `pendevo-core`, 13 supervisor and 12 process tests with `fakesvc`, 1 forbidden-API check. Run 8 times in a row without a failure.

**Wrong or unclear in the spec**
- The state diagram has no Starting → Stopping, yet the milestone asks for "stop during start". Added it. Also added Crashed → Stopped, so a user can clear a crashed service.
- "Restart = stop + start under the same lock" conflicts with "slow work never runs under a lock" (waiting for the exit and the ports takes up to 15 s). Resolved like this: the restart enters `Stopping { then_start: true }`, which rejects or ignores every other command, the waits run outside the lock, and the new process is spawned in the same lock hold that records the stop as finished.
- `cargo test --workspace` does not rebuild another crate's binary, so tests in `pendevo-core` silently used a stale `fakesvc.exe`. The tests that run it now live in the `fakesvc` crate and use `CARGO_BIN_EXE_fakesvc`.
- Windows reuses PIDs almost at once when tests run in parallel, so "is PID N still running" is not a reliable check. The tests open a process handle before the stop and wait on it.
- A Job Object reports zero active processes a moment before the last process handle is signalled. The supervisor's stop is already done by then. A test checking right after the stop needs a short wait.
- `SleepAwareClock::now` could go backwards by a few nanoseconds while asleep (two readings of the system clock). A unit test caught it, and it is fixed.
- Not done in this milestone, on purpose:
  - Graceful stop (`mysqladmin shutdown`, wait 20 s) and `fakesvc --ignore-term` come with MySQL in milestone 5. Every service is killed through its job for now.
  - Logging every state change with `tracing` comes when the app sets up logging. `tracing` is not a dependency yet.
  - The app feeding `WM_POWERBROADCAST` into `SleepAwareClock` is milestone 7 and 8 work.
