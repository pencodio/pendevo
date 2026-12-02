# PenDevo MVP implementation plan

Tracks progress through the milestones in `docs/pendevo-mvp-spec.md` ("Instructions for Claude Code").
Milestones are done in order; the next one starts only when the current one meets its "done when" check.
After every change: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

| # | Milestone | Status |
|---|---|---|
| 1 | Workspace, `platform::windows` (Job Object, `CreateProcessW` wrapper), `fakesvc` | ✅ Done (2026-11-30) |
| 2 | Service state machine and supervisor | ✅ Done (2026-11-30) |
| 3 | Catalog and installer (download, verify SHA-256, unzip) | ✅ Done (2026-11-30) |
| 4 | Project model, database instances, databases, users, ports, config generation | ✅ Done (2026-11-30) |
| 5 | Real services: PHP with Apache or Nginx, MySQL, Redis, Mailpit, Node/Bun, Web proxy, project commands, logs | ✅ Done (2026-11-30) |
| 6 | Project templates | ✅ Done (2026-11-30) |
| 7 | egui UI (every screen 1.1–4.1) | ⏳ In progress |
| 8 | Crash safety and orphan recovery | ✅ Done |
| 9 | Release hardening | ⏳ In progress |
| 10 | Custom domain suffix (such as `.test` or `.pendevo`): a small DNS server on 127.0.0.1 and a Windows NRPT rule for that suffix, one UAC prompt to set up. Out of MVP scope in the spec; agreed on 2026-12-01 to build it last | ✅ Done (see the summary; Windows 10 and antivirus checks left) |
| 11 | Config of each database instance: fields in a new dialog 2.8, an override file per instance, Redis password; the Database instances card leaves Settings. Agreed on 2026-12-02 | ⏳ In progress |
| 12 | Local HTTPS: a PenDevo root CA (like mkcert) trusted in the user's certificate store, a certificate per project domain, served by the Web proxy. Agreed on 2026-12-02 | Planned |
| 13 | PostgreSQL as a database engine | Planned |
| 14 | Share a project over the internet with a Cloudflare tunnel (`cloudflared`) | Planned |
| 15 | Turn PHP extensions on and off in the UI | Planned |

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
- The resume test first used a 0.2 s margin and failed once while the machine was busy. It now uses a 2 s timeout, a 3 s listen delay and a resume at 1.8 s.
  - The app feeding `WM_POWERBROADCAST` into `SleepAwareClock` is milestone 7 and 8 work.

## Milestone 3: catalog and installer

**Built**
- `assets/catalog.json`: 21 releases compiled into the exe, each with HTTPS addresses and a SHA-256.
  - PHP 7.4 to 8.6 (NTS x64).
  - Apache 2.4.71 (Apache Lounge VS18).
  - Nginx 1.31.10 mainline, 1.30.8 stable and 1.28.3 legacy.
  - MySQL 8.4.13 and 8.0.46 (5.7.44 added later, see design updates J.1; MariaDB LTS releases added later, see J.2).
  - Redis 8.12.0, Mailpit 1.34.0, Bun 1.4.5, Node.js 26.13.1 and 24.22.3, Composer 2.11.3, CA bundle 2026-11-05.
- `paths`: `PENDEVO_HOME`, else the exe folder if writable, else `%LOCALAPPDATA%\PenDevo`; `bin`, `etc`, `logs` and `run` under `<data>`.
- `catalog`:
  - `ComponentKind` and `Release`.
  - `Catalog::load` merges the built-in list, `<data>\catalog.cache.json` (the last refresh) and `<data>\catalog.extra.json` (the user's own additions). A broken extra file is an error that names the file.
  - Every entry is checked before use: HTTPS only, a 64-hex SHA-256, and a version, root and file name that cannot leave `bin\<kind>`.
- `catalog::refresh`: reads the official lists for PHP (`releases.json`), Node.js (`index.json` + `SHASUMS256.txt`), Redis, Mailpit and Bun (GitHub releases, asset `digest`) and Composer (`/versions` + `.sha256sum`). The parsers are pure functions tested with samples. A failing source is reported and does not stop the others. PHP end-of-life dates come from a table in the code.
- `catalog::download`: `ureq` with `https_only` (also on redirects), a "PenDevo/<version>" user agent, a fallback to the next address (PHP and MySQL move old releases to an archive folder), progress, cancel, and a check that the whole body arrived.
- `catalog::install`: download, verify SHA-256, unpack into `bin\.staging`, check, then rename into `bin\<kind>\<version>`.
  - Unpacking uses `enclosed_name`, so a zip-slip entry rejects the whole archive. It unwraps either the given `root` folder or a single top folder, and skips symlinks.
  - The check: required files exist, and the program runs with its version flag inside a Job with a minimal environment (`php -v`, `httpd -v`, `mysqld --version`, and so on). A missing DLL (`0xC0000135`) gives a message pointing to the Visual C++ Redistributable.
  - A `.pendevo-installed.json` marker is written last. A folder without it counts as not installed and is replaced on the next install.
  - `remove` and `installed_versions` are here too.

**Done when**
- ✅ PHP, Apache and MySQL install into `bin\` on Windows: `php_apache_and_mysql_install_from_the_official_sources` (ignored by default, about 330 MB; `cargo test -p pendevo-core --test install -- --ignored`). PHP 8.4.28, Apache 2.4.71 and MySQL 8.4.13 downloaded, verified, unpacked and run in 72 s.
- ✅ `the_official_version_lists_can_be_read` reads every refresh source without a failure.

**Tests:** 61 unit tests in `pendevo-core` and 11 installer tests with zips made in the test (unwrapping, explicit root, zip-slip, wrong checksum, missing file, a program that fails its check, single-file download, install twice, leftovers from an unfinished install, cancel). Plus 2 ignored network tests.

**Wrong or unclear in the spec**
- MySQL and Nginx publish no SHA-256 (MySQL only has MD5 on a page that blocks scripts; Nginx only has PGP signatures). PenDevo computed the hashes from the official downloads, and the entries say `"sha256_source": "pendevo"`. That is why these two use the built-in list only and are not refreshed.
- Apache, PHP, MySQL and Redis need the Microsoft Visual C++ Redistributable. The spec does not say who installs it. For now the installer detects the missing DLL and tells the user. Bundling or offering the redistributable is a decision for the owner.
- The spec does not say where the Composer list comes from. It is refreshed from getcomposer.org, which publishes SHA-256 files.
- Not done in this milestone, on purpose:
  - Blocking Remove while a project or instance uses the version is milestone 4 (projects do not exist yet).
  - Warnings for OneDrive or long paths in `PENDEVO_HOME` come with the UI (milestone 7).
  - Resuming a partial download is not supported; a failed download starts over.

## Milestone 4: projects, database instances, ports and config generation

**Built**
- `settings`: `<data>\settings.json` with every field defaulted. The defaults come from screen 4.1: proxy on port 80; ports from 8080, 3000, 9100, 3307, 6380, 1025 and 8025; PHP 512M / 128M / 300 s / UTC; buffer pool 128M. It is written through a temporary file.
- `project`: `<data>\projects\<name>\project.json`.
  - `ProjectId` and domain checks: `a-z 0-9 -`, and the domain ends in `.localhost`. Names PenDevo uses itself (`proxy`, `adminer`) and Windows device names are refused.
  - The runtime is an enum: PHP, with its exact PHP and web server versions, backend port, first php-cgi port and worker count; or Node/Bun, with its exact version and app port.
  - Also stored: PHP overrides, the Node tab, environment variables, On start commands, proxy timeout, Behaviour and Xdebug.
  - Functions to load, save and delete a project. Delete keeps the code folder and databases.
  - Conflict checks for name, domain and ports against other projects and instances. A PHP project reserves its whole php-cgi block (one port per worker).
  - `projects_using` and `instances_using` give the list for blocking Remove in Components.
- `ports::allocate`: picks the first free block of N consecutive ports from a range, skipping every reserved port.
  - `reassign_ports` gives new ports to the roles whose port is busy, or to the roles asked for. Never a port of another project, nor the project's own old ones.
- `databases`:
  - `instance`: `<data>\instances.json`, data folder `<data>\data\<instance>`, name suggestion `mysql-8.4`. Switching to another release series is refused once the instance holds data.
  - `secret`: generated passwords (20 letters and digits, from `getrandom`). Passwords are stored DPAPI-encrypted as hex; `protect_secret` and `unprotect_secret` live in `platform::windows`.
  - `admin`: builds every SQL statement from checked names:
    - CREATE and DROP DATABASE.
    - CREATE USER for `127.0.0.1` and `localhost`, with GRANT and REVOKE as the difference between old and new access.
    - Reset password, delete user, set root password.
    - The `--init-file` that creates `pendevo_admin`, and the one-time root recovery file.
    - Copy URL and Copy .env text.
- `services` (config only; the processes come in milestone 5):
  - A `{{placeholder}}` renderer that fails on any missing value.
  - `EffectivePhp`: project overrides on top of the Settings defaults. `post_max_size` is never below `upload_max_filesize`. The web server's upload limit follows it, and the FastCGI timeout follows `max_execution_time`.
  - `php.ini`:
    - Only extensions whose DLL exists are enabled, including `gd2` on PHP 7.4 and no OPcache DLL on 8.5+.
    - CA bundle for curl and openssl, `mail()` to Mailpit.
    - Xdebug lines when on. `php.override.ini` is appended last.
  - `httpd.conf`:
    - Only modules that exist are loaded. Own `PidFile`. Logs go through `rotatelogs.exe`.
    - `LimitRequestBody` and `ProxyTimeout` are kept in step with PHP.
    - `IncludeOptional apache.override.conf`.
  - Project `nginx.conf`:
    - Own pid file and every `*_temp_path` under `etc\<project>`.
    - `try_files` to `index.php` for Joomla, WordPress and Laravel. `client_max_body_size` and `fastcgi_read_timeout` are kept in step.
    - Includes `nginx.override.conf`.
  - `my.ini`: `bind-address=127.0.0.1`, `mysqlx=OFF`, `performance_schema=OFF`, small buffer pool, optional `sql_mode`, no binary log.
  - Web proxy:
    - `nginx.conf`: one worker, `worker_shutdown_timeout 10m`, the `$connection_upgrade` map, a default server and `include sites/*.conf`.
    - One route file per project: `Host $host`, X-Forwarded headers, WebSocket upgrade, `client_max_body_size 0`, `proxy_read_timeout`, and a 502 page.
    - `write_proxy_files` also deletes routes of projects that no longer exist.
  - `write_php_project` and `write_my_ini` write the files. They create the folders Nginx and PHP need, and create empty override files once; those files are never rewritten.

**Done when**
- ✅ Snapshot tests (`insta`) for `httpd.conf`, `nginx.conf`, `php.ini` and `my.ini`, one per version in the catalog: 8 PHP, 1 Apache, 3 Nginx and 2 MySQL. Also snapshots for the proxy config and its routes, and for `php.ini` with overrides, Xdebug and an override file.
- ✅ Port reassign works: `reassign_replaces_only_busy_ports`, `reassign_moves_a_fastcgi_block_when_one_worker_port_is_busy`, `forced_reassign_of_a_node_project`.
- Extra check, beyond the spec: `the_servers_accept_the_generated_config` (ignored by default; it downloads the components once into `target\tmp\real-config`). The real servers accept the generated files:
  - `httpd -t` prints "Syntax OK".
  - `nginx -t` passes for a project and for the Web proxy.
  - `php -m` loads curl, openssl, mbstring, pdo_mysql and OPcache without a warning, and `curl.cainfo` points at `cacert.pem`.
  - `php-cgi -v` runs.
  - `mysqld --validate-config` passes.

**Tests:** 109 unit tests in `pendevo-core` (18 config snapshots), 11 installer, 13 supervisor and 12 process tests, 1 forbidden-API check; 3 ignored tests that use the network.

**Wrong or unclear in the spec**
- The spec gives two log size limits: "about 50 MB" (Service-specific rules) and a default of 20 MB (Log pipeline); the design 4.1 shows 50 MB. The default is 20 MB, from the more specific Log pipeline text.
- The spec does not say where database instances are stored. They are in `<data>\instances.json` (one new file; no new folder).
- MySQL 8.4 deprecates wildcard characters in GRANT database names. PenDevo still needs them twice:
  - "All databases, including new ones" is granted on `\`%\`.*`, which is the only way to cover future databases without global admin rights.
  - In real names, `_` is escaped (`shop\_db`) so a grant matches only that database.
  - Both need a fresh check when a MySQL 9.x series is added.
- Typed database passwords cannot contain a backslash, because its meaning in a SQL string depends on `sql_mode`. Generated passwords are letters and digits only.
- DPAPI ties stored passwords to the Windows account. A data folder copied to another machine (the spec calls it portable) keeps the databases, but PenDevo has to ask for those passwords again.
- `php.override.ini` is "loaded last" by appending its content at the end of the generated `php.ini`. PHP has no include directive, and a scan folder would load `php.ini` twice.
- The proxy sends `Host $host` as the spec says. With a proxy port other than 80, `$host` drops the port, so WordPress would build URLs without it; `$http_host` would keep it. To decide when the proxy port setting is built (milestone 7).
- Apache's `rotatelogs.exe` uses `-n 3`, so the rotated files are named `apache-error.log.1` and `.2`, not `apache-error.1.log` as the log pipeline text says for other logs.
- Not done in this milestone, on purpose:
  - Running the SQL through the instance's `mysql` client as `pendevo_admin`, MySQL first start and root recovery restarts: milestone 5 (they need a running MySQL).
  - The php-cgi worker fallback (N separate processes behind an Nginx `upstream` or Apache balancer): milestone 5 decides whether it is needed. The ports are already reserved as a block.
  - Redis and Mailpit config: milestone 5.

## Milestone 5: real services, project commands and logs

**Built**
- `process::supervisor`:
  - `GracefulStop`: an optional stop command (for MySQL, `mysqladmin shutdown`). It runs in its own Job, and the service gets `wait` to exit before the job is terminated. A failing command falls back to the kill at once.
  - `process_count()`: the processes in the service's job.
  - `fakesvc` gained `--stop-file` and `--touch` to test this.
- `logs`:
  - `clean`: a `vte` parser that turns raw output into styled lines.
    - Handles SGR colours (16, 256 and RGB, also the colon form), `\r` overwrites, and a "screen cleared" marker.
    - Cuts lines at 4000 characters.
    - `local_url` finds the `Local: http://...` line.
  - `rotate`: rotation over the size limit at start, keeping 2 old files.
    - `LogWatcher` checks every 5 s while services run: copy-truncate by default, rename then `nginx -s reopen` for Nginx files. Apache rotates its own logs through `rotatelogs`.
  - `tail`: `LogTail` polls a file every 100 ms into a 5000-line ring buffer.
    - Shows a marker when the file was rotated, jumps ahead when more than 4 MB behind, and gives a rate hint above 2000 lines/s.
    - `merge_by_time` makes the "All" view.
- `runtime`:
  - `env::Environment`: the explicit environment block. It starts from the system one, minus the variables that would leak into a project (`PHPRC`, `NODE_OPTIONS`, `PORT`, ...).
  - `oneshot`: short commands (installs, `nginx -t`, `mysql`) in their own Job, with a timeout and cancel. `cmd.exe /D /S /C` for command lines.
  - `project::ProjectRunner`: `prepare` checks the components, writes the config and builds every service. `start` runs the installs, then each service in order, and stops what it started when one fails. `stop` goes web server, php-cgi, then the project's processes.
    - PHP: php-cgi with `-b`, `-c`, `PHPRC`, `PHP_FCGI_CHILDREN` and `PHP_FCGI_MAX_REQUESTS=0` (auto-restart), then Apache or Nginx.
    - Node/Bun: the first command is the dev server, which must open the app port within `start_timeout_secs`. Environment: `PORT`, `HOST`, `BROWSER=none`, `FORCE_COLOR=1`, `NPM_CONFIG_PREFIX`, and `NODE_OPTIONS` with the DNS preload in front of the user's own options.
    - Installs when needed: `composer install` when `vendor` is missing; `npm`/`pnpm`/`yarn`/`bun install` when `node_modules` is missing. A reinstall removes `node_modules` and uses the lockfile's clean install. Output goes to `install.log`; a failure stops the start.
    - `{port}` in commands, one log per process (`app.log` for the dev server), `local_url()`.
  - `assets/lib/pendevo-dns.cjs`, written to `<data>\lib`: `dns.lookup` and `dns.promises.lookup` resolve `*.localhost` to 127.0.0.1.
  - `mysql::MysqlServer`:
    - First start: `--initialize-insecure` into an empty data folder, then a one-time `--init-file` that creates `pendevo_admin`.
    - Ready only when the server sends its protocol greeting; the init file is deleted then, on every outcome.
    - Graceful stop through `mysqladmin shutdown` (20 s, then kill), no auto-restart.
    - `recover_root` restarts once with the root recovery file.
    - `run_sql` runs SQL through the instance's `mysql` client from a temporary file.
  - `shared`: `redis.conf` and the Redis service, stopped with `redis-cli shutdown` (10 s, then kill) so it saves its data first. Also the Mailpit service, with its database in `<data>\data\mailpit`.
  - `proxy::ProxyServer`: the shared Nginx with auto-restart.
    - Route changes go through one queue: gather for 200 ms, write the files, `nginx -t` once, then `nginx -s reload` once.
    - A failed test puts the previous files back. `update` returns a ticket that tells the outcome.
  - The proxy's default page now lists every project with its domain.

**Done when**
- ✅ A PHP page is served through both web servers and through `<name>.localhost` on the proxy: `php_is_served_through_both_web_servers_and_the_proxy`. It also checks:
  - The php-cgi worker count through the job.
  - An alias added through the reload queue.
  - The 502 page of a stopped project.
  - That every port is free after stop.
- ✅ MySQL keeps its data across a restart: `mysql_keeps_its_data_across_a_restart`. It covers:
  - First start with initialize.
  - Database, table and UTF-8 row created, graceful stop ("Shutdown complete" in the error log), restart, row read back.
  - A refused statement, and root recovery.
- ✅ A Next.js folder without `node_modules` installs and serves with one Start, and hot reload works through the domain: `nextjs_installs_serves_and_hot_reloads_through_the_domain` (Next.js 16.4.6, Node 24).
  - The HMR WebSocket upgrades (101) through the proxy.
  - An edit of `app/page.js` shows up through `real-next.localhost`.
  - A server-side `fetch` of a `*.localhost` URL works through the DNS preload.
- Extra: `redis_and_mailpit_start_and_stop`. Redis answers PING, and a key written before a stop is still there after the restart ("DB saved on disk" in its log). Mailpit answers SMTP and HTTP.
- The four tests are ignored by default (they download components and npm packages). Run them with `cargo test -p pendevo-core --test real_services -- --ignored`.

**Measured** (debug build, this machine)
- PHP stack start (php-cgi + web server): 0.7–1.5 s.
- php-cgi with `PHP_FCGI_CHILDREN=4`: 10 processes in the job (php-cgi processes plus their `conhost.exe`); the test checks at least 5.
- MySQL 8.4.13: first start with initialize 41–48 s; graceful stop 1.6–1.8 s.
- `npm install` of Next.js: 14–27 s; the dev server then opens its port in under 1 s.
- Redis graceful stop, including the final save: 0.1 s.
- Whole nightly run: about 114 s.

**Tests:** 130 unit tests in `pendevo-core`, 15 supervisor, 12 process and 11 installer tests, 1 forbidden-API check; 7 ignored tests that use the network (2 installer, 1 real config, 4 real services).

**Not done yet** (later milestones or follow-ups)
- Wiring the runtime into the app: commands, snapshot, log views and the `LogWatcher` (milestone 7).
- "Terminal window" run mode and its detection, the Bun DNS preload, the port-owner lookup for a busy port, and database backup and import.
- The php-cgi worker fallback left open in milestone 4 is not needed: `PHP_FCGI_CHILDREN` works with the Windows PHP 8.4 build (the job holds the parent and its workers). The reserved port block stays, in case an older PHP needs it.

**Wrong or unclear in the spec** (found by the real-service tests)
- Apache `mod_proxy_fcgi` on Windows:
  - `SetHandler "proxy:fcgi://127.0.0.1:<port>"` glues the `E:/...` path onto the port, which gives "DNS lookup failure".
  - With a slash after the port, `SCRIPT_FILENAME` arrives as `i://127.0.0.1:<port>/E:/...`, which gives "No input file specified".
  - The config now uses the slash plus a `ProxyFCGISetEnvIf` that keeps only the `E:/...` part.
- Nginx on Windows fails `nginx -t` with "could not build server_names_hash" as soon as a name like `www.real-apache.localhost` is used. Both Nginx templates now set `server_names_hash_bucket_size 128`.
- MySQL opens its TCP port before it runs the init file and before it accepts clients. A port check alone says "ready" too early: clients are dropped, and deleting the init file can race with MySQL opening it. Readiness is now the protocol greeting.
- The first MySQL start (initialize plus start) takes longer than the 40 s start timeout on this machine. The 40 s applies to `mysqld` itself; initialize has its own 5-minute limit.
- `NODE_OPTIONS` is parsed like a shell line, so `--require "E:\..."` loses its backslashes. The preload path is given with forward slashes.
- Next.js 16 serves hot reload on `/_next/hmr`, no longer on `/_next/webpack-hmr` as the spec implies. It also blocks cross-origin dev requests, but allows `**.localhost` by default, so the proxy domain needs no `allowedDevOrigins`. With another suffix (`.test`) the proxy sends the `.localhost` twin as the Origin of `/_next` requests (design updates I.3).
- The Redis build in the catalog runs on the Cygwin runtime. Paths on its command line must be `/cygdrive/e/...`; inside `redis.conf`, `E:/...` works.
- Deliberate change from the spec, agreed on 2026-11-30: the spec stops Redis with a plain kill. On Windows a kill cannot be caught, so every write since the last `save` point (up to an hour) would be lost: sessions, and queued jobs, which would disappear without an error. Redis is now stopped with `redis-cli shutdown`, which saves `dump.rdb` first; the kill follows after 10 s or when the command fails.
- The Cygwin Redis build writes nothing to the append-only output file the supervisor gives it, so its log stayed empty. Redis now writes `logs\<instance>\redis.log` itself (`logfile` in `redis.conf`), and its console output goes to `redis-console.log`.
- `pendevo_admin`'s password goes to `mysqladmin` and `mysql` through `MYSQL_PWD` in their environment block, so it never shows on a command line. MySQL marks this as deprecated; `--defaults-extra-file` is the fallback if it is removed.
- `npm` still reads the user's own `~/.npmrc` (the test log shows a warning from it). The spec does not say whether projects should be isolated from it.
- `conhost.exe` counts in the job's process count, so "worker count = process count" needs that allowance.

## Milestone 6: project templates

**Built**
- `templates` (the spec's `templates.rs`, split into a folder):
  - `build_project`: turns the New project form (`NewProject`, with a `RuntimeChoice` of PHP or Node.js/Bun) into a project record. It checks that the template fits the runtime, picks free ports and fills in the template's On start commands and web root (`default_commands`, the spec's "Template defaults" table).
  - `Creator::create`: checks the folder, creates the files and saves the project.
    - Existing folder: the folder must exist.
    - Blank with PHP: any folder; an empty one gets a one-line `index.php` (`phpinfo()`).
    - Every other template, Blank with Node.js or Bun included: the folder must be missing or empty, otherwise "... is not empty. Use Existing folder to add it as a project."
    - On a failure nothing is saved and the files already written stay (PenDevo never deletes a code folder).
  - Scaffolders run through the project's runner, in its environment (the project's Node or PHP first on `PATH`), with output in the project's `create.log`, a 20-minute limit and cancel. None of them installs packages; the first Start does, as for any project.
    - Laravel: `composer create-project laravel/laravel . --no-interaction --prefer-dist`.
    - Next.js: `npx --yes create-next-app@latest . --yes --use-npm --skip-install --disable-git --no-agent-feedback`.
    - Nuxt: `npx --yes nuxi@latest init . --template minimal --packageManager npm --no-install --no-gitInit --force`.
    - Vite: `npm create vite@latest . -- --template react-ts|vue-ts --no-interactive`.
    - Bun projects use `bunx` / `bun create` and `--use-bun`.
  - `templates::cms`: the latest Joomla release from GitHub (the full package zip and its SHA-256 digest) and the latest WordPress from `api.wordpress.org/core/version-check/1.7/` (the zip and its `.sha1` file). The zip is downloaded into `<data>\run`, checked, unpacked into the project folder (WordPress's `wordpress/` folder is unwrapped) and deleted.
  - `templates::detect` for Existing folder: the runtime (PHP when there is `composer.json` or a top-level `.php` file, else Node.js, or Bun with a Bun lockfile), the package manager from the lockfile, the `package.json` scripts and dependencies, `public` as web root for a Laravel-like folder, and `suggest_command` (the spec's "Suggested start command" table, without `--` for pnpm, yarn and Bun).
- `project::PhpRuntime` gained an optional `node` version. The runner puts that Node first on `PATH` for the project's npm commands (Laravel's Vite), with `NPM_CONFIG_PREFIX` and the DNS preload, as for Node projects.
- `ProjectRunner`: `run_once` (one command to its end in the project's environment, with its own log), `php_line` and `composer_line`.
- Installs before start now follow the spec's start sequence:
  - `npm install` and the like run when `node_modules` has no install marker (`.package-lock.json`, `.modules.yaml`, ...) or the lockfile is newer than it.
  - `composer install` runs when `vendor/composer/installed.json` is missing or older than `composer.lock`. The vendor folder comes from `config.vendor-dir` in `composer.json`.
- `platform::windows::sha1_file`: SHA-1 through Windows CNG (`BCryptHashData`), only for the WordPress check.
- `ports::is_free` now also binds 0.0.0.0 and IPv6, and asks whether anything answers on 127.0.0.1 or [::1] (see below).
- The nightly tests' shared helpers moved to `crates/core/tests/common`.

**Done when**
- ✅ Each template creates a project that starts and serves its home page on Windows:
  - `php_templates_serve_and_the_cms_installers_finish`: Blank PHP on Nginx, Existing folder with PHP files on Apache, WordPress 7.1.5 on Nginx, Joomla 6.2.1 on Apache.
  - `laravel_template_serves_its_home_page`: Laravel on Nginx with Node 24; the Start runs `npm install`, then php-cgi, Nginx and Vite.
  - `node_templates_serve_their_home_pages`: Next.js 16.4.6, Nuxt (minimal), Vite with React and with Vue, each on Node 24.
- ✅ The Joomla and WordPress installers reach their database step:
  - WordPress: `/` redirects to `setup-config.php`, whose step 1 shows the database form.
  - Joomla: `/` redirects to `installation/`, which shows the database fields.
- ✅ Both finish with a database and a user made with the same SQL as Databases (`admin::create_database` and `admin::create_user` with access to that database only) on a real MySQL 8.4:
  - WordPress through its own web steps: `setup-config.php?step=2` writes `wp-config.php`, `install.php?step=2` installs, and the home page shows the site title.
  - Joomla through its CLI installer (`installation\joomla.php install --no-interaction ...`), then the home page shows the site name.
- Run with `cargo test -p pendevo-core --test real_templates -- --ignored --nocapture`.

**Measured** (debug build, this machine)
- WordPress: find the release, download (about 25 MB), SHA-1 check and unpack: 11–12 s.
- Joomla: the same with SHA-256: 14–20 s.
- `composer create-project laravel/laravel`: 122 s (packages not cached). Its first Start: `npm install` 10 s, then the three services in under 1 s.
- Scaffolders with a warm npm cache: `create-next-app` 0.7–1.7 s, `nuxi init` 1.5–1.9 s, `create-vite` 0.6–1.2 s.
- `npm install` on the first Start: Next.js 36–44 s, Nuxt 22 s, Vite 5–8 s.
- Nightly runs: PHP templates 198 s, Laravel 136 s, Node templates 97 s.

**Tests:** 142 unit tests in `pendevo-core`, 15 supervisor, 12 process and 11 installer tests, 1 forbidden-API check; 10 ignored tests that use the network (2 installer, 1 real config, 4 real services, 3 real templates). The milestone 5 nightly tests still pass.

**Not done yet** (later milestones or follow-ups)
- The New project form, the On start commands dialog and "Open a terminal in the folder after creating" (milestone 7). The core API they call is `build_project`, `check_conflicts` and `Creator::create`.
- Watching a Not set up folder for `package.json` needs the `notify` crate (named in the spec). Adding it in milestone 7 was agreed on 2026-11-30. `detect` and `suggest_command` are ready for it.
- Version hints from `.nvmrc`, `.node-version` and `engines.node` when a folder is added.
- The Bun variants of Next.js, Nuxt and Vite are built but not covered by a nightly test.

**Wrong or unclear in the spec** (found by the template tests)
- **Port checks by binding miss other programs on Windows.** A Node 18 app on this machine listened on 0.0.0.0:3000 and [::]:3000, yet binding 127.0.0.1:3000, 0.0.0.0:3000 and [::]:3000 all succeeded. PenDevo gave port 3000 to the Next.js project, and the start was reported Running because the other app answered. `is_free` now binds and also tries to connect (50 ms per address); a port that answers is busy. The spec's "check the backend port by binding" should say "bind, and nothing answers".
  - Later (after 7.7a2): binding 0.0.0.0 and [::] made Windows Firewall ask the user about `pendevo.exe` (and every test program). `is_free` now binds only 127.0.0.1 and [::1] (still catching Hyper-V/WSL reserved ranges) and reads Windows' table of listening sockets (`GetExtendedTcpTable`, IPv4 and IPv6) for listeners on any address; the connect probe is kept only as a fallback when the table cannot be read. The test that listens on 0.0.0.0 and [::] is `#[ignore]`d, as it raises the firewall prompt; it passes with `--ignored`.
- **WordPress publishes no SHA-256.** Only `<zip>.sha1` (and MD5) exist; `.sha256` returns 404. The download is checked with SHA-1 through Windows CNG, against the rule "Downloads ... with SHA-256 checks". The file comes over HTTPS from `downloads.wordpress.org`, so this is weaker but not unchecked. Deliberate change from the spec, agreed on 2026-11-30.
- **A prompt does not fail with stdin = NUL, it waits.** Joomla's CLI installer (Symfony Console) asked for the public folder and hung until the 300 s timeout. Template commands must pass their own non-interactive flag (`--no-interaction`, `--yes`, `--no-interactive`).
- The "Template defaults" table has no Node version for PHP projects, but Laravel runs `npm run dev`. `PhpRuntime` now has an optional `node`; Laravel requires it.
- Vite and Nuxt listen on `localhost` by default, which can be ::1 only on Windows, while the proxy forwards to 127.0.0.1. Their template commands add `--host 127.0.0.1` (the table has only the port flags).
- Laravel's `npm run dev` starts Vite on its own port (5173), not on a port PenDevo reserves. Two Laravel projects running at once give the second Vite another port; `public/hot` follows, so pages still work, but the port is not in the project's reservation.
- The spec names one file, `templates.rs`. It is a folder (`mod.rs`, `cms.rs`, `detect.rs`) because the CMS downloads and the folder detection are separate concerns.

## Milestone 7: egui UI

Too large for one step, so it is built in the order below. Each step ends with fmt, clippy and tests passing, and each screen with the preview loop (preview screenshot next to `design\render.ps1 -Only <screen>`).

| Step | What | Status |
|---|---|---|
| 7.1 | Crates; `core::api` (`Snapshot`, `Command`); app skeleton: fonts, icons, `Theme`, `pen` helpers, sidebar, `Page` routing; `dev/fixtures.rs` and `--preview` / `--screenshot`; `egui_kittest` harness | ✅ |
| 7.2 | Projects: 1.1 to 1.1h, the ··· menu 1.2 and 1.2b, Services strip, filter, sort, list columns | ✅ |
| 7.3 | Project page: 1.3 to 1.3g, the log view widget | ✅ |
| 7.4 | Dialogs 1.4, 1.4b, 1.5, 1.6 | ✅ |
| 7.5 | Databases: 2.1 to 2.7 | ✅ |
| 7.6 | Services, Components, Settings: 3.1 to 3.4, 4.1 | ✅ |
| 7.7a | `core::engine`: the command thread, worker threads and `Snapshot` publishing; projects, database instances, Web proxy and Mailpit start, stop and restart; component install, removal and catalog refresh; Save settings, Open, Clear log, power events, the close sequence; `main.rs` runs the engine | ✅ |
| 7.7a2 | Data folder layout cleanup (see "Data folder layout, agreed changes" below), before 7.7b | ✅ |
| 7.7b1 | Database admin: database list, create and drop, users, access, passwords, root recovery, backups | ✅ |
| 7.7b2 | Import and restore (dialog 2.7): `.sql`, `.sql.gz`, `.zip`, PenDevo backups, collation mapping, progress and cancel | ✅ |
| 7.7b3 | Database tools: Adminer (component, PHP built-in server, `adminer.localhost`) and HeidiSQL | ✅ |
| 7.7c1 | Projects: create (with missing versions installed first), save, delete, reassign ports, reinstall, Use this | ✅ |
| 7.7c2 | Terminals: Open terminal here, activate scripts, the shell from Settings (`Snapshot.auto_terminal`) | ✅ |
| 7.7c3 | Running in terminal detection, Stop… for a terminal process, the wrong-port warning | ✅ |
| 7.7c4a | The `package.json` folder watch (`notify`) | ✅ |
| 7.7c4b | Run in a terminal window and Bring window to front | ✅ |
| 7.7d1 | Single instance | ✅ |
| 7.7d2 | Copy diagnostics and Check for updates | ✅ |
| 7.7d3 | Xdebug download and the PHP tab's Xdebug switch | ✅ |
| 7.8a | Toasts, taskbar flash on errors, the "Stopping services" view, window persistence | ✅ |
| 7.8b | Keyboard shortcuts (Ctrl+N, Ctrl+F, Ctrl+L, Esc, Ctrl+S) | ✅ |
| 7.8c | Sleep and resume: pause start timeouts and health checks across sleep | ✅ |
| 7.8c2 | Log hints in the Logs tab (node-gyp, `.localhost` resolve, MySQL connection lost after resume) | ✅ |
| 7.8d | The app log `pendevo.log` | ✅ |
| 7.8e | `egui_kittest` snapshots for each screen, size and build time, milestone summary | ✅ |
| 7.8e2 | Fill the empty snapshot fields: framework, RAM of each process tree, Mailpit message count | ✅ |
| 7.8e3 | The Web proxy also listens on [::1], so tools that try it first (Node 18) reach `*.localhost` | ✅ |
| 7.8g | One PenDevo per Windows session, whatever its folder; a copy in another folder names the running one | ✅ |
| 7.8h | Real test of the Node DNS preload through the project environment (Node 18 and 24) | ✅ |
| 7.8i | Crash toasts with View log and Restart | ✅ |
| 7.8j | Saving project settings restarts only the affected processes | ✅ |
| 7.8f | Manual run of every MVP feature (with the user) | |

**Notes so far**
- `egui-phosphor` 0.14 (the newest) depends on egui 0.36, not the pinned 0.37. Only its font bytes and glyph constants are used, and the font is added to egui 0.37's `FontDefinitions` by PenDevo's own code; its `add_to_fonts` cannot be called. Cargo builds egui 0.36 once as an unused dependency (build time only; nothing of it is linked).
- 7.2 differences from the designs, on purpose: the list is sorted by the saved sort (Name by default, as the spec says), so rows appear in another order than in the pictures; process names are mono regular (no mono bold is embedded); the 1.1b preview uses Sort: Last started so the starting row is on screen. The Filter chips are a little narrower than in the HTML, so 1.1e fits all ten on two lines instead of showing "+2 more".
- 7.3 differences from the designs, on purpose: the PHP table shows all seven settings (the rendered picture squashes it to four); the Xdebug title has no version, as there is no Xdebug component yet (7.7); the composer.json PHP requirement note and the .htaccess rule count are not shown, as `FolderInfo` has neither; the Logs tab hint ("terminal") follows the saved project, not the unsaved draft; log symbols the mono fonts lack (such as Next.js's "✓") are drawn as a look-alike ("√").
- 7.4 differences from the designs, on purpose: the real Projects page stays visible under the dimmed layer (the pictures show an empty page); Delete project's button stays disabled until the name is typed, as the spec says (the picture shows it red with an empty field); the Vite template adds a React | Vue switch beside the app port (no design); Stop… for a process started from a terminal has no design and uses the shared dialog frame. Escape and ✕ close a dialog; a click on the dimmed page does not, so a half-filled form is not lost. New project → Browse uses `rfd` (Stack: UI extras), the only Windows call the app crate makes itself.
- 7.5 differences from the designs, on purpose:
  - Instances are shown as "MySQL 8.4"; the stored name (also the data folder) is folder-safe, "mysql-8.4", so Add database instance's Name field shows that form.
  - Data the core does not keep is not shown: the date a password was set and the table count of a database.
  - Backup dates are shown in UTC until the core gives the local time zone (7.7).
  - The instance's Log button opens the Service log dialog (3.4), added in 7.6.
  - Edit access lists the real GRANT and REVOKE statements, one per host, with `_` escaped as MySQL needs (`old\_test`).
  - Drop database (type the name, "Back up and drop"), Delete user and Root password have no design; they use the shared dialog frame. Root password reuses the Reset password layout, and an empty password means no password.
  - Passwords are decrypted only when copied; the screen shows a mask, also in the connection URL.
- 7.6 differences from the designs, on purpose:
  - Services: the process table follows the project order of the snapshot; buttons in the shared-service cards sit at the top of the card, not centred. Log lines never wrap (spec).
  - Components lists full versions ("PHP 8.4.15") and every version in the catalog. Cancel in Install component only closes the dialog; the download goes on and is cancelled from the Components page.
  - Times ("running since 07:41", "checked today 09:12") are shown in UTC until the core gives a local offset.
  - Settings: the core has no setting for the data folder, so Data folder is read-only. Version dropdowns show full versions and "Newest" (the newest installed) instead of the short labels in the picture. Save is enabled only when the draft differs from the saved settings, and shows what is wrong when a field does not parse. Copy diagnostics is greyed out until the core can build the report (7.7).
  - Two cards in a row share a height; the row remembers the taller card from the last frame, so the first frame after a change can be uneven.
- Data folder layout, agreed changes (step 7.7a2, done). The spec's "`data/<instance>`" and its other paths stay the reference; these are deliberate changes:
  - Instance data moves from `<data>\data\<instance>` to `<data>\databases\<instance>`, and Mailpit's database from `<data>\data\mailpit` to `<data>\mailpit\mailpit.db`.
  - Projects and instances no longer share folders (today a project and an instance with the same name write into the same `etc\<name>` and `logs\<name>`): `etc\projects\<name>`, `etc\instances\<name>`, `logs\projects\<name>`, `logs\instances\<name>`.
  - Every log lives under `<data>\logs`: `logs\proxy\` (was `proxy\logs`), `logs\mailpit\`, `logs\pendevo.log`.
  - `etc` holds only generated config. Runtime files move to `run`: `run\projects\<name>\{temp, sessions, *.pid}` and `run\proxy\{temp, nginx.pid}`.
  - Unfinished downloads move from `bin\.downloads` to `<data>\downloads`, so `bin` holds only installed components.
  - Unchanged, as the spec says: npm global packages in `bin\node\<version>\global` and the Xdebug DLL in `bin\php\<version>\ext`.
  - Update `Paths::create_folders`, the code that builds these paths, the tests and fixtures. No migration code: nothing has shipped; move any existing local data by hand.
  - Also fix in the engine: `AddInstance` must call `validate_instance_name` (an empty name now reports "already exists").
- Font change (after 7.7b3, from the new designs and `design/tokens.json`): Noto Sans Regular and SemiBold replace Nunito and Patrick Hand everywhere. Screen titles 24 SemiBold, dialog titles and the app name 20, section titles 17, service names 17, project names 14, instance titles 20, sidebar items 14 Regular, buttons 13 (small and tiny buttons 12). The `hand` font family is gone; `theme.bold` is SemiBold. All snapshot pictures were accepted again.
- 7.8j notes:
  - On save of a running project the engine prepares a new runner and calls `ProjectRunner::take_over`: a process whose spec (command, environment, ports) and start-time files (`php.ini`, the web server's config in `etc`, a terminal window's script) are unchanged keeps running and moves to the new runner; the others restart with `restart_parts` (web server stopped before php-cgi, started after it).
  - PHP commands list `php.ini` as an input (PHPRC), so a PHP override or Xdebug restarts php-cgi and the workers but not the web server. A save that changes nothing that runs restarts nothing.
  - The whole project still restarts when installs are due, when processes were added, removed or renamed (a PHP or web server version change renames them), or when one of them is not running. New phase `Restarting` shows the project as Starting meanwhile; a process that fails to start gets an error toast.
  - Real test: `a_saved_change_restarts_only_the_affected_processes`.
- 7.8i notes:
  - `engine/crashes.rs` watches each snapshot: a project process (not an install step), an instance, the proxy or Mailpit that reached Running and then ends Crashed with no automatic restart gets one error toast ("X stopped unexpectedly (exit code N). Check its log, then restart it."). A failed start gets no crash toast; the start already reports it.
  - `Notice.action` names the service; the toast then shows View log (the project's Logs tab on that process, or the Service log dialog) and Restart (which also closes the toast). Restart of a crashed proxy sends Start.
- 7.8h notes:
  - `node_processes_resolve_localhost_names_to_ipv4` builds a Node project's environment with `ProjectRunner::terminal_environment` (the same `add_node` its processes use), checks `NODE_OPTIONS` is the preload followed by the user's own options, and runs `http.get` and `fetch` to `*.localhost` against a server on 127.0.0.1 only.
  - Passes on Node 24.22.3 and Node 18.20.8. Without the preload Node 18 fails there with `ECONNREFUSED ::1`, so projects on Node 18 were already safe before 7.8e3; that step matters for programs PenDevo does not start.
  - The test runs every Node in the test data's `bin\node`; Node 18 was put there by hand with an install marker, since the catalog no longer offers it.
- 7.8g notes:
  - The spec asks for one running PenDevo; the lock was per data folder, so a copy in another folder ran beside the first and lost port 80. The mutex is now `Local\PenDevo` for the whole session.
  - The running copy writes its PID and root folder to `%TEMP%\pendevo-instance.txt`. A second start from the same folder brings that window to the front (restored when minimised); from another folder a Windows message box names the running folder, and OK shows it. The second copy then ends without starting anything.
  - The design preview and the tests never take the lock.
- 7.8e3 notes:
  - Measured on this machine: Windows answers `::1, 127.0.0.1` for `*.localhost`. Node 18 tries only `::1` and fails with `ECONNREFUSED ::1` against a server on 127.0.0.1; Node 20+ (`autoSelectFamily`) and PHP's curl (`*.localhost` is loopback since curl 7.85) work. No hosts entry is needed.
  - The proxy adds `listen [::1]:<port>` to its default server and every route when [::1] is free at start. Binding port 80 on [::1] needs no admin rights.
  - [::1] taken by another program: the proxy still starts on 127.0.0.1 (`ServiceSpec::ipv6_optional`) and a warning toast names the program (PID 4 is shown as "Windows (HTTP.sys)"). No IPv6 at all: 127.0.0.1 only, no warning.
  - `ports::is_free` is now `is_free_on_ipv4` plus `ipv6_loopback`; the listening table tells [::1]-only sockets apart.
  - Project web servers stay on 127.0.0.1: the proxy reaches them there, and `*.localhost` always goes through the proxy.
  - Checked with a real Node 18.20.8 (put by hand in the test data's `bin\node`, since the catalog no longer offers 18): `real-nginx.localhost` through the proxy answers; with [::1] held by another socket it does not reach the proxy. The real test runs this step only when a Node 18 is there.
- 7.8e2 notes:
  - Framework: `detect::framework_name` reads the dependencies of `package.json` when the folder is read (Next.js, Nuxt, Astro, SvelteKit, Remix, Angular, NestJS, Vite, Hono, Elysia, Fastify, Koa, Express, in that order); the project page, the Server column and the suggestion bar show it for Node and Bun projects.
  - RAM: the working set of each running process and everything below it (Toolhelp parent links, `K32GetProcessMemoryInfo`), read at most every 2 s, for the Services table.
  - Mailpit: every 5 s while it runs, a worker asks `GET /api/v1/messages?limit=1` on 127.0.0.1 over plain HTTP (no proxy) and keeps `total`.
  - `ProcessView::children` stays empty: no screen shows it.
- 7.8d notes:
  - `applog::init` (called in `main.rs` right after the folders are resolved) sends `tracing` events to `<data>\logs\pendevo.log` through `tracing-subscriber`'s plain formatter (UTC time, level, message). `tracing-appender` from the Stack table is not used: it rotates by time, and PenDevo rotates by size; the file moves to `pendevo.1.log` at start when it is over 10 MB.
  - Logged: every service state change (name, from, to, PID; a crash as ERROR with its reason), every toast at its level, sleep and resume, and a panic (a hook before the abort). Copy diagnostics picks the ERROR and panic lines.
- 7.8c2 notes:
  - The Logs tab drew `ProcessView::hint`, but the engine never filled it. `logs::hints::find_hint` now reads the newest 300 lines of each process (all its log files, merged by time), newest first, and the first known problem wins: node-gyp in a failed install step; `::1:<MySQL port>` (the 1.3d design hint); `ENOTFOUND`, `getaddrinfo` or `Could not resolve host` with a `.localhost` name (with the target project's internal URL when the name is a known domain or alias, and for a Node app with the resolve switch on the cross-env sentence and a **Copy flag** button for the `--require` flag); a lost MySQL connection within 5 minutes after the last resume (`ECONNRESET` only with `127.0.0.1:<MySQL port>`).
- 7.8c notes:
  - The sleep-aware clock, `PowerSuspend`/`PowerResume` and the 10-second grace already existed; nothing sent the commands. The engine now registers `PowerRegisterSuspendResumeNotification` with a callback when it starts (`platform::windows::watch_power`) instead of reading `WM_POWERBROADCAST` on the main window, so the core needs no window handle (a deviation in mechanism, not in behaviour). Suspend pauses the clock; resume waits the grace period, then lets the clock run and counts one resume, which restarts running start timeouts at full length. Windows may report one wake-up twice (`PBT_APMRESUMEAUTOMATIC` and `PBT_APMRESUMESUSPEND`); only the first counts.
  - Not tested with a real sleep yet: that is part of the manual run (7.8f).
- 7.8b notes:
  - `app.rs` reads the shortcuts once per frame before drawing. Ctrl+N (only when the Web proxy is installed, like the button), Ctrl+F (opens Projects and focuses the search) and Ctrl+L (Logs tab of the open project page) are ignored while a text field has focus or a dialog is open. Ctrl+S sets `UiState::save_shortcut` for the frame; the project page footer and the Settings page treat it as a click on Save when Save is enabled. Esc closes the Filter popup or the ··· menu, leaves egui popups and dialogs to close themselves, and otherwise goes back from a project page to Projects.
- 7.8a notes:
  - Toasts have no design screen; they use the Sketchbook tokens (popup frame, a dot in the level colour, a Dismiss button) and sit in the lower right corner of the page, newest lowest, at most four at once. Info and success fade after 5 s, warnings after 8 s (hovering restarts the timer), errors stay until dismissed. Each notice id is shown once. A new error while the window is not in front flashes the taskbar button (`FlashWindowEx` with `FLASHW_TIMERNOFG`, in `platform`). The toasts have no action buttons (the spec's **View log** and **Restart** on a MySQL crash): `Notice` carries text only.
  - Closing the window cancels the close, sends `StopAllForExit` and replaces every page with the "Stopping services" card (spinner and what is still stopping); the window closes when `closing.done`. `main.rs` still waits after `run_native` returns, as a fallback.
  - Window persistence was already in place (`persist_window` with `persistence_path` = the data folder); egui-winit keeps a window saved on a missing monitor inside the visible ones.
  - Preview and snapshot screens `toasts` and `closing` were added (no design HTML).
- 7.7d3 notes:
  - Turning the switch on when `bin\php\<version>\ext\php_xdebug-*.dll` is missing starts an "Xdebug" task. It reads https://xdebug.org/download, picks the newest release (no alpha, beta or RC) of the NTS x86_64 DLL for the project's PHP series, and takes the SHA-256 from the link's title. If the page cannot be read, it uses a built-in table (3.5.3 for PHP 8.1 to 8.5, checked on 2026-12-01). It downloads over HTTPS into `downloads`, checks the hash, moves the DLL into `ext`, then saves the project with `xdebug = true`. A running project restarts as a whole (the same deviation as 7.7c1: the spec restarts only php-cgi). Turning it off just saves. `Installed::scan` now finds the DLL, so `php.ini` gets the Xdebug lines.
  - The PHP tab shows no download progress yet; the switch turns on when the download ends, and a failure gives an error toast.
- 7.7d2 notes:
  - Copy diagnostics sends `CopyDiagnostics` with the display scaling the window sees; the engine builds the report (`diagnostics::report`) from a fresh snapshot and puts it in `Snapshot::clipboard`, and the app copies each new id once. The report has the version and build, Windows (read from the registry, "Windows 11" from build 22000), the scaling, the folders with their warnings, installed components, projects with their processes (state, port, PID), instances, the proxy and Mailpit, the proxy routes, the error toasts still listed, and the last 50 error lines of `pendevo.log`. Since 7.8d `pendevo.log` exists, so that part is filled.
  - Check for updates asks `https://api.github.com/repos/pencodio/pendevo/releases/latest` on a worker thread. A newer tag gives a toast and opens the release page (only pages under `github.com/pencodio/pendevo/releases/`). No release (HTTP 404, the case today) counts as up to date. Nothing is downloaded.
  - Toasts are not drawn yet (7.8), so the results only show once the toast layer exists.
- 7.7d1 notes:
  - `single_instance::claim` creates the named mutex `Local\PenDevo-<first 16 hex digits of SHA-256 of the lower-case root folder>` before the engine starts and writes the process ID to `<data>\run\pendevo.pid`. A second start for the same folder reads that file, brings the first window to the front (the same window search as Bring window to front) and exits without starting an engine. If the mutex cannot be created at all, PenDevo runs without the lock.
- 7.7c4b notes:
  - In the Terminal window mode each app process runs as the shell from Settings → Terminal, started with `CREATE_NEW_CONSOLE` inside the service's own Job Object (no log file, no automatic restart). PowerShell gets its script as `-EncodedCommand` (no quoting problems, and the execution policy does not apply); the command itself runs through `cmd.exe --% /D /S /C`, as in the Logs mode, so `npm` runs `npm.cmd`, not `npm.ps1`. cmd runs a small batch file `run\projects\<project>\<process>-window.cmd` (`chcp 65001`, `title`, `call <command>`, the exit code). Deviation: the exit file is `run\projects\<project>\<process>.exit`, not `run\<project>-<process>.exit`.
  - States: Running as before (port or no port). With "Keep the window open" a reader polls the exit file every 0.5 s; a code other than 0 makes the process Crashed while its window stays open on the error. When the shell exits, a failed exit code is a crash, anything else (the user closed the window, the command ended cleanly) is Stopped. Stop and Restart terminate the job, which closes the window, also a window kept open on a crash. A command that ended with code 0 in a kept window stays Running until the window is closed.
  - Bring window to front: `EnumWindows` finds the first visible window owned by the shell or a process below it (its `conhost.exe`), then `AllowSetForegroundWindow`, `ShowWindow(SW_RESTORE)` when minimised and `SetForegroundWindow`. A tab in Windows Terminal is not found; a toast says so.
  - `crates/core/tests/terminal_window.rs` opens real console windows, so it is `#[ignore]`d; run it with `--ignored` (passes for pwsh 7 and cmd).
- 7.7c4a notes:
  - The engine watches every project's code folder (`notify`, not recursive). A change to `package.json`, a lockfile, `composer.json` or `.htaccess` reads that folder again, so the suggestion bar follows without a restart. The watched folders follow project create, save and delete; a folder that does not exist yet is tried again when the window gets focus, which also reads every folder.
- 7.7c3 notes:
  - Every 2 seconds (and when the window gets focus) the engine reads the listening sockets (`GetExtendedTcpTable`, IPv4 and IPv6, with owner PIDs) and the process list (`CreateToolhelp32Snapshot`) for Node and Bun projects PenDevo is not running. A listener on the app port belongs to the project when its program (`QueryFullProcessImageNameW`) is inside the project's runtime or code folder, or when its parent chain reaches a shell PenDevo opened for the project. The scan is skipped when no project needs it. It runs whether or not the window is visible: the engine does not know about the window, and the scan only reads two tables.
  - Such a project shows Running in terminal (`ProjectView.terminal_process`). A process from the project's terminal that listens on another port (not one reserved by PenDevo) gives `ProjectWarning::WrongPort`.
  - Stop… ends only the process the row showed, after the user confirmed: `OpenProcess(PROCESS_TERMINATE)` and `TerminateProcess` on it and every process below it (children first), never the shell above. The engine waits up to 3 s for the port to be free, then reads the tables again.
  - Not built: the "Start while running in a terminal" dialog (Stop it and start here / Keep it). The row has no Start button in that state; a Start from elsewhere gets a toast that says to use Stop… first.
- 7.7c2 notes:
  - Open terminal here starts the shell directly (`CreateProcessW`, `CREATE_NEW_CONSOLE`) in the project folder with the project's environment block: the same block its processes get (runtime folders first on `PATH`, `PHPRC`, `PORT`, `NPM_CONFIG_PREFIX`, `NODE_OPTIONS`, the Environment tab). PHP projects also get a `composer` command: a `composer.cmd` shim in `run\projects\<name>\bin` that runs Composer on the project's PHP and `php.ini`.
  - Terminals are not services: each shell gets its own job without kill-on-close, so it stays open when PenDevo closes. The engine keeps the shell's PID per project (for the Running in terminal detection, 7.7c3).
  - Shells: Auto is `pwsh.exe` (on `PATH`, then `%ProgramFiles%\PowerShell\7`), then `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`, then `cmd.exe`. A chosen shell that is missing falls back to Auto with a toast. PowerShell starts with `-NoLogo -NoExit -Command "Write-Host '<banner>'"`, cmd with `/K echo <banner>`; the banner is "PenDevo: <name> - <runtime versions>". `Snapshot.auto_terminal` is filled at start and when the window gets focus.
  - `activate.ps1` (UTF-8 with BOM, so Windows PowerShell 5.1 reads non-ASCII paths) and `activate.cmd` hold only the variables that differ from PenDevo's own environment. They are written on Copy activate command and on every Open terminal here, and rewritten after a save that changes the runtime or the Environment tab, with a toast that open terminals keep the old versions.
- 7.7c1 notes:
  - Create project is a task (`TaskKind::CreateProject`). The engine builds the project record first (template check, free ports, the chosen port, edited On start commands) and checks it against every other project, instance, the Web proxy, Mailpit and Adminer (`adminer.localhost`); a problem fails the task at once and the dialog shows it. Versions that are not installed (and Composer for Laravel) are downloaded first, inside the same task ("Downloading PHP 8.4.15"), then the template runs. Projects still being created count as taken, so two creations cannot pick the same name, domain or ports.
  - New PHP projects get 4 PHP workers (spec default); the dialog has no workers field.
  - Save project: a running project restarts as a whole when anything it runs changed (everything but "start when PenDevo opens"). The spec's "restarts only what changed" (only php-cgi for a PHP version change) is not done yet: the runner is built for the whole project at start. A Node major change or Node ↔ Bun sets `needs_reinstall`.
  - The proxy reloads by itself (without a toast) after a create, a delete, a port change or a route change, when it runs.
  - Delete project stops a running project first and deletes once it has stopped. The code folder and databases stay.
  - Reassign ports needs the project stopped and gives new ports only to ports another program holds now; when every port is free, nothing changes and a toast says so.
  - Reinstall dependencies: a running project restarts with a clean install (`node_modules` removed, lockfile install); a stopped one reinstalls at its next start. Projects without an npm or Bun install step get a toast.
  - Use this saves the suggestion as the process "dev" and adds the npm or Bun install step when it is missing.
- 7.7b3 notes:
  - Adminer is a component (`bin\adminer\<version>\adminer.php`, the MySQL-only build `adminer-<v>-mysql.php` from GitHub releases with its SHA-256 digest). The first click installs it when it is missing and opens it once the install ends.
  - It runs as `php -S 127.0.0.1:<port>` on the newest installed PHP, with its own `etc\adminer\php.ini` (mysqli, mbstring, openssl; sessions in `run\adminer\sessions`; errors in `logs\adminer`). The port is the first free one from the Web port range and counts as reserved while Adminer runs. `run\adminer\www\index.php` wraps Adminer so it accepts an empty password (a new instance's root has none); MySQL still checks every login.
  - The proxy gets PenDevo's own routes next to the projects' (`ExtraRoute`): `adminer.localhost` while Adminer runs. The browser opens through the proxy after the route is reloaded, or on Adminer's own port when the proxy is off. The address names the server and the instance's first user and database (root when there is no user); the user types the password.
  - Adminer stops with the app (after the proxy in the shutdown order).
  - HeidiSQL is looked for in `%ProgramFiles%\HeidiSQL`, `%ProgramFiles(x86)%\HeidiSQL` and on `PATH` at start and whenever the window gets focus (`Snapshot.heidisql`). It is started with `--nettype=0 --host="127.0.0.1" --port=<port> --user="<user>"` and no password. When it is missing the button reads "Install HeidiSQL" and opens heidisql.com's download page.
  - Checked with the real PHP 8.4 and Nginx: the login page loads with mysqli, an empty-password login reaches MySQL, and `adminer.localhost` answers through the proxy.
- 7.7b2 notes:
  - The `mysql` client reads the dump from a pipe (`spawn_with_input`, `oneshot::run_with_input`): a feeder thread reads the file in 1 MB buffers, line by line, and writes it to the client's stdin, so the file is never loaded whole. Progress is bytes of the source file read (compressed bytes for `.sql.gz`). Cancel stops the client's job; the feeder's next write then fails and it ends.
  - `.sql.gz` (and PenDevo's backups) are decompressed on the fly; a `.zip` must hold exactly one `.sql`, which is unpacked to `run\` first (step "Unpacking") and deleted afterwards.
  - Collations: names after `COLLATE` or `collation_connection` that the server does not list in `information_schema.COLLATIONS` are replaced: `_bin` → `<charset>_bin`; `_cs` → `<charset>_0900_as_cs` or `_bin`; otherwise `<charset>_0900_ai_ci`, `_unicode_520_ci`, `_unicode_ci`, `_general_ci`, the first the server knows. The changes show in the task's status line while it runs and in the success toast.
  - Whole-line `USE …;` and `CREATE DATABASE …;` statements become comments, so a dump made with `--databases` (or by phpMyAdmin) still goes into the database the user picked.
  - "Drop all tables" drops and re-creates the database with its own default character set and collation, which also removes views, routines and events; grants stay. Only databases with a valid PenDevo name can be emptied this way.
  - The client's output is appended to `logs\instances\<instance>\import.log` with a heading per import. A failure names the last lines (`ERROR 1064 … at line N`), the log and the backup made before the import; the dialog shows that message as it is.
  - Checked with the real server: the backup `.sql.gz` restored into another database, a dump with `utf8mb4_uca1400_ai_ci` and a `USE` line imported with the mapping listed, and a broken dump reported with `ERROR 1064`.
- 7.7b1 notes:
  - The engine keeps each MySQL instance's database list (name and size from `information_schema`, with `information_schema_stats_expiry = 0` so sizes are current) and reads it again after a start and after every database or user command. A stopped instance shows no databases.
  - Backups: `mysqldump --single-transaction --routines --triggers --default-character-set=utf8mb4 --result-file=…` into `run\`, then gzip (flate2) into `backups\<instance>\<db>-<yyyy-mm-dd-hhmm>.sql.gz` through a `.part` file. The date is local time (`GetLocalTime`); a second backup in the same minute gets `-2`, `-3`. The dump has no `CREATE DATABASE` or `USE`, so it can be restored into a database of another name. A backup is a task (Dumping, then Compressing with bytes) and can be cancelled.
  - Drop always backs up first, as one task; when the backup fails or is cancelled the database is not dropped. After the drop, users that had access to it lose it (REVOKE, best effort) and it leaves their saved access list.
  - Users, access, passwords and root: the statements from `databases::admin` run as `pendevo_admin` on a worker; `instances.json` changes only after the server accepted them. Only users created in PenDevo can be changed. Forgot root password restarts the instance once with the recovery init file.
  - Database and user commands need the instance running and not busy; otherwise a toast says to start it first.
  - Checked with the real server: `real_services` → `mysql_keeps_its_data_across_a_restart` now also lists databases, creates a user, changes its access and password, dumps, compresses and lists a backup, and drops the database.
- 7.7a2 notes:
  - Every folder of the layout comes from one `Paths` method (`project_etc`, `project_logs`, `project_run`, `instance_etc`, `instance_logs`, `proxy`, `proxy_logs`, `proxy_run`, `mailpit`, `mailpit_logs`, `downloads`, `app_log`); `Instance::data_folder` gives `databases\<instance>`. The app gets the same layout from `Folders::paths()` and no longer spells out folder names.
  - Nginx (projects and the proxy) uses `run\…` as its prefix and gets its error log with `-e`, so the prefix needs no `logs` folder. Checked with the real servers: `real_config` and `real_services` (PHP through Apache, Nginx and the proxy; MySQL; Redis; Mailpit) pass. The Next.js test was not run (it downloads npm packages).
  - CMS template zips also go to `<data>\downloads`.
  - Not moved: MySQL's PID file and one-off SQL files stay in `run\` (`run\<instance>.pid`); the plan did not list them and they cannot collide with `run\projects` or `run\proxy`.
  - `delete_files` now also removes `run\projects\<name>` and takes `&Paths`.
  - The pictures of 1.3d, 1.3e, 2.1 and 2.2 show the new paths (`logs\projects\…`, `data\databases\mysql-8.4`); the design HTML still shows the old ones, on purpose.
- 7.7a notes:
  - Commands of 7.7b to 7.7d were not handled at first and got a warning toast; since 7.7d3 every command has a handler and that fallback is gone.
  - Not filled in yet: RAM and child processes of a process, Mailpit's message count, the detected framework, terminal windows, `Snapshot.auto_terminal`.
  - Settings gained `mailpit_start_on_open` (default on) for Services → Mailpit → Start on open.
  - An instance added before its version is installed (the first-run box) starts when the install ends.
  - Snapshots are published after each command or worker report, when a service changes state, and at least every 2 seconds.
  - When the window closes, `main.rs` sends `StopAllForExit` and waits up to 60 s for the engine to stop projects, the proxy, Mailpit, Redis and MySQL in that order. The "Stopping services" view comes in 7.8.
- The General, Node, Environment and Proxy tabs have no design screens; they use the Runtime tab's card and rows.
- The first-run box sends `Install` for each ticked component and, for MySQL, `AddInstance` on :3307; the engine starts the instance once the download has finished (7.7a).
- The design preview and the snapshot tests freeze the UI clock at the fixtures' time (`fixtures::NOW_MS`), so relative times never change a picture.
- `design\render.ps1` fails under Windows PowerShell 5.1 because Edge writes to stderr and the script sets `$ErrorActionPreference = "Stop"`. It works with PowerShell 7: `pwsh -File design\render.ps1`.

### Milestone 7 summary

**Built**
- Every screen and dialog of the designs (1.1 to 4.1) in egui, drawn only from the core's `Snapshot`, with the Sketchbook theme, Noto Sans and Phosphor icons, the design preview (`--preview`, `--screenshot`) and the comparison with the rendered designs.
- The engine behind them: projects (create, start, stop, restart, edit, delete, reassign ports), the install steps, the Web proxy, Mailpit, Redis, MySQL instances with databases, users, access, backups and imports, components (install, remove, refresh the catalog), settings, terminals and the activate scripts, the terminal-window run mode, processes started from a terminal, folder watching, single instance, diagnostics, the update check and Xdebug.
- App plumbing: toasts and the taskbar flash, the "Stopping services" view, keyboard shortcuts, sleep and resume, log hints, `pendevo.log`, and the window size and position kept in the data folder.

**Done when**
- `egui_kittest` snapshot tests for each screen: done. All 33 design screens and the two screens without a design (toasts, Stopping services) have a test.
- Manual run on Windows of every item in MVP features: not done yet (7.8f, with the user).

**Measured** (this machine, 20 threads; also in the README)
- `pendevo.exe` release, stripped: 17.4 MB (10.7 MB at milestone 1). The three embedded Noto fonts are 1.8 MB of the growth; the rest is the UI code and its dependencies (not measured per crate).
- First build: release 1 min 27 s, debug 1 min 48 s. After changing one app file: debug about 3 s, release 27 s.

**Tests:** 297 pass and 15 are ignored (network, real services, real templates, terminal windows, the firewall-prompting port test). That is 196 unit tests in `pendevo-core`, 56 app tests (35 snapshots, 2 shortcut tests and unit tests), 15 supervisor, 12 process, 11 installer and 5 engine tests, plus the app log test and the forbidden-API check.

**Not done yet**
- The manual run (7.8f), including a real sleep of 10 minutes (spec: "Milestone test" under Sleep and resume).
- `ProcessView::children` stays empty (no screen shows it). RAM, framework and the Mailpit count are filled since 7.8e2.
- Toasts have no action buttons (View log, Restart on a MySQL crash): `Notice` carries text only. Done later in 7.8i.
- Saving a project restarts the whole project; the spec restarts only what changed. Done later in 7.8j.

**Wrong or unclear in the spec**
- `egui-notify` (Stack table) is not used: the toasts need the theme's frames and colours and are a few lines of egui, drawn in `ui/notifications.rs`. One dependency fewer to keep in step with the pinned egui.
- `tracing-appender` rotates by time. PenDevo rotates by size, so `pendevo.log` is written through `tracing-subscriber` and moved aside at start when it is over 10 MB.
- `WM_POWERBROADCAST` needs the window's message loop, which winit owns. `PowerRegisterSuspendResumeNotification` with a callback gives the same events to the core without a window.
- `egui-phosphor` 0.14 is built for egui 0.36; only its font and glyph names are used, which works with egui 0.37.
- The exit file of a terminal window lives in `run\projects\<project>\` (with the other runtime files of the project), not in `run\`.
- With Windows Terminal as the default terminal app, a console window is a tab that belongs to neither the shell nor `conhost.exe`, so **Bring window to front** cannot find it and says so.

## Milestone 8: crash safety and orphan recovery

Spec: "Crash safety and orphan recovery". Done when: the app killed from Task Manager leaves
nothing running, and re-attach works.

Already in place from earlier milestones: `panic = "abort"` in both profiles, the panic hook
writing `logs\pendevo-crash.log`, `SetErrorMode(SEM_NOGPFAULTERRORBOX)`, kill-on-close Job
Objects for every service, and the single instance (7.8g).

| Step | What | Status |
|---|---|---|
| 8.1 | `platform::windows`: a process's identity (creation time and program path) and adding a running process tree to a new job | ✅ |
| 8.2 | `Service::adopt`: a stopped service takes over a running process (new `Adopt` event in the state machine) | ✅ |
| 8.3 | Runtime record `run\processes.json`: each running service's owner, PID, creation time and program, rewritten when it changes | ✅ |
| 8.4 | Launch check: recorded processes still alive (same creation time, program under `<data>\bin`) are offered as **Re-attach** or **Stop**; start-on-open waits for the choice | ✅ |
| 8.5 | A start blocked by a port held by a program from `<data>\bin` says "left over from a previous PenDevo session" with **Stop** | ✅ |
| 8.6 | Settings → **Clean up orphans**: lists processes from `<data>\bin` that no PenDevo service holds, and stops them | ✅ |
| 8.7 | Session end (`WM_QUERYENDSESSION` / `WM_ENDSESSION` on a hidden window of the core): stop everything, MySQL gracefully, before Windows logs off | ✅ |
| 8.8 | Real tests: `pendevo.exe` killed from outside leaves nothing running; re-attach of a project and of MySQL | ✅ |

Notes:
- **Wrong or unclear in the spec:** "verify the exe path is under `<data>\bin`" does not fit a
  project's own processes, which run through `cmd.exe`. A record matches when the PID, the
  creation time and the recorded program are all the same; a reused PID fails the creation
  time check. The "port busy" message and Clean up orphans do require a program under
  `<data>\bin`.
- Adminer is not recorded: it holds no data, and Clean up orphans finds a left-over one.
- Clean up orphans skips processes that belong to any Job Object: PenDevo's services and the
  dev servers in its terminals all run in one, so only true orphans are listed.
- A killed `pendevo.exe` ends every service through the kill-on-close jobs; the fakesvc test
  `killing_the_supervisor_leaves_no_child` covers it without real servers, and H2 of
  the manual test with them.
- At log off the hidden window asks Windows to wait (`ShutdownBlockReasonCreate`) and
  `WM_ENDSESSION` returns only after every service stopped, at most 60 s.

### Milestone 8 summary

Built:
- `run\processes.json` records every running service process (owner, PID, creation time,
  program).
- At launch, records whose process still runs are offered in **Services still running**:
  **Re-attach** (`Service::adopt` moves the tree into a new job, MySQL keeps its graceful
  stop, a project restarts only processes that are gone) or **Stop**. Start-on-open waits.
- A start blocked by a port held by a stray program from `<data>\bin` says "left over from
  a previous PenDevo session" with **Stop**.
- Settings → **Clean up orphans** lists and stops programs from `<data>\bin` outside any job.
- Log off and shutdown stop every service (MySQL gracefully) through a hidden window.
- Real test `services_left_by_a_previous_session_are_re_attached` passes: MySQL and a PHP
  project keep their PIDs after re-attach, the page keeps answering, and the new session
  stops them (MySQL with "Shutdown complete").

Fixed along the way: `process_identity` treated an ended process that someone still held a
handle to as running; it now checks the exit time. The engine reads the records before its
first snapshot, which rewrites the file.

Left: manual checks H5 to H8 (`docs/manual-test.md`).

## Milestone 9: release hardening

Spec: "Release checklist". Done when: every item in the checklist is ticked. Items that need
another machine, a reboot or an outside service are done by the user; the plan marks them.

| Step | What | Status |
|---|---|---|
| 9.1 | `cargo fmt --check`, clippy `-D warnings` and every test pass; `panic = "abort"` in the release profile | ✅ |
| 9.2 | Version info in `pendevo.exe` (company, product, version); the binary is not packed; static C runtime checked (no `vcruntime*.dll` import). `crates/app/build.rs` (winresource) writes the version info; `scripts/check-release.ps1` checks all three on a release build | ✅ |
| 9.3 | Catalog check: every fixed version downloads, SHA-256 verified where the source publishes it. Ignored test `every_built_in_release_downloads_and_matches_its_checksum` (about 1 GB): all 22 releases download and match the catalog SHA-256; PHP, Redis, Mailpit, Bun, Composer and Adminer also match the published SHA-256 (Apache, Nginx, MySQL publish none; Node and the CA bundle are not in the current lists). The PHP sizes in the catalog were rounded from releases.json and are now exact | ✅ |
| 9.4 | `PHP_FCGI_CHILDREN` on the bundled PHP builds; multi-process fallback if it has no effect, tested with 4 parallel requests. Ignored test `every_php_build_serves_four_requests_in_parallel`: all 8 PHP builds (7.4 to 8.6) hold 10 processes in the job and answer 4 requests of 2 s in 2.0 s, so the fallback is not needed | ✅ |
| 9.5 | Server-side `*.localhost` matrix (Node fetch, http.get, axios with and without the preload; Bun; PHP curl and `file_get_contents`; `curl.exe`) on this machine; results in the README; Hint and Copy internal URL cover what fails. Ignored test `server_side_localhost_matrix`: every client works on this Windows 11 build, even without the preload, because Windows itself resolves `*.localhost` to `::1` and `127.0.0.1`. The Windows 10 column is a user check (9.9) | ✅ |
| 9.6 | README: install, "Unknown publisher / SmartScreen", SHA-256 of release files, `OFL.txt` shipped. `OFL.txt` goes into the release zip from `assets/fonts/` (step 9.7) | ✅ |
| 9.7 | Build workflow: GitHub Actions builds the release from a tag and publishes the SHA-256 (written here; pushing and tagging wait for the user). `.github/workflows/release.yml` follows the spec and adds a `scripts/check-release.ps1` step; the Package step was run locally with pwsh (zip holds `pendevo.exe` and `OFL.txt`, the SHA-256 file matches). Its first real run waits for the user to push a tag | ✅ |
| 9.8 | Soak test (10 projects, 2 hours, random kills, no orphans, no handle growth): written here, run after the user agrees. `real_soak.rs` (`ten_projects_survive_random_kills`, length from `PENDEVO_SOAK_MINUTES`). A 3-minute trial found that a killed Apache or Nginx stayed Crashed; the owner chose automatic restart like php-cgi (spec updated, regression test `a_killed_web_server_restarts`). After the fix the trial passed: 17 kills, slowest recovery 0.9 s, handles 322 → 322, no orphans. The 2-hour run is still to do | ⏳ |
| 9.9 | User checks: kill from Task Manager with 3 projects, reboot with MySQL, clean Windows 10 VM without the VC++ Redistributable, no OpenGL 2+ / VM, Windows 10 and 11 `*.localhost`, Unikey and EVKey, window sizes, VirusTotal | |

## Milestone 10: custom domain suffix

Not in the spec's MVP ("Out of scope": domain suffixes other than .localhost); the owner asked on
2026-12-01 to build it last, from the spec's "After the MVP" idea. Done when: with the suffix set to
`.test` and the rule set up, a browser, PHP curl and `curl.exe` reach `http://<name>.test`
through the Web proxy, and `.localhost` still works.

Decisions (owner, 2026-12-01):
- The suffix is typed freely (`a-z 0-9 -`), `.test` suggested; refused: HSTS-preloaded suffixes
  (`.dev`, `.app`, `.page` and the like), `.local` (mDNS) and common real TLDs. The default stays
  `.localhost`.
- Changing the suffix renames the domains and aliases of existing projects (`shop.localhost` →
  `shop.test`) after a confirmation that lists the changes. The proxy keeps answering the
  `.localhost` names too.
- Admin rights: only when the user presses Set up or Remove, PenDevo starts `reg.exe` elevated
  (one UAC prompt) to write or delete one NRPT rule. PenDevo itself never runs elevated, and the
  screen shows the exact command so it can be run by hand instead. This is an exception to spec
  rule 10 ("no self-elevating code"), written into the spec. If antivirus scans flag it, the
  button is dropped and only the command is shown.

| Step | What | Status |
|---|---|---|
| 10.1 | Settings: domain suffix with validation; renaming project domains and aliases; the proxy answers both `<name>.<suffix>` and `<name>.localhost` | ✅ `domains.rs` (normalize, refuse HSTS-preloaded, real and special TLDs); `proxy.domain_suffix`; changing it moves every project's domain and aliases, Adminer follows; each route also answers the `.localhost` twin. The confirmation list is drawn in 10.5 |
| 10.2 | DNS server in the core on 127.0.0.1:53 (UDP and TCP): A → 127.0.0.1 for the suffix, nothing else; unit tests with DNS packets | ✅ `dns.rs`: A → 127.0.0.1 for `<name>.<suffix>`, empty answer for other types, REFUSED for other names; UDP and TCP threads in the core; runs only while the suffix is not `.localhost`, follows suffix changes; `Snapshot.dns` shows its state. Checked with Windows' nslookup on 127.0.0.1:53 |
| 10.3 | NRPT rule: read its state from the registry; Set up and Remove through an elevated `reg.exe` | ✅ `nrpt.rs` writes `<data>\etc\dns\pendevo-dns-rule.reg` (the values `Add-DnsClientNrptRule` writes, fixed key name); Set up / Remove run one elevated `cmd.exe /d /s /c "reg.exe … && sc.exe control Dnscache paramchange"` (one UAC prompt; `paramchange` makes Windows read the rule at once and needs admin too); the rule state is read from HKLM without elevation, again on window focus; `Snapshot.dns` carries the state and both commands. Not yet run for real (10.6) |
| 10.4 | The Node DNS preload and the log Hints know the suffix | ✅ `PENDEVO_DNS_SUFFIXES` (`localhost,test`) is set next to the preload; the preload answers those suffixes (checked with Node 24: callback and promise lookups give 127.0.0.1, other names go to Node); Hints recognise the custom suffix, map the `.localhost` twins and point at Settings › Web proxy |
| 10.5 | UI: Settings (suffix, rule state, Set up / Remove, the command), New project and the Domain fields; snapshots | ✅ Settings › Web proxy: the suffix is a text field; Save with a new suffix opens "Change the domain suffix" listing every renamed domain and alias; while a custom suffix is saved the card shows the DNS server and Windows rule state, Set up / Remove and the command with Copy (for Command Prompt as administrator). New project's Domain field, aliases and note use the suffix; Services shows `*.<suffix>`. New snapshots `dns` and `suffix`; `4.1` and `orphans` updated (the suffix box is editable now) |
| 10.6 | Real test: Windows resolves `<name>.test` through the rule (one UAC prompt by the owner); the server-side matrix again | ✅ `real_dns_rule`: with PenDevo's DNS server on 127.0.0.1:53, one UAC prompt set up the rule and Windows resolved `pendevo-check.test` and `api.shop.test` to 127.0.0.1 at once (2 ms). Set up and the test skip the prompt when the rule is already right, and the rule is kept. The server-side `*.localhost` matrix passes again |
| 10.7 | Spec, README and milestone summary | ✅ Spec: "Custom domain suffix" under the proxy, Settings and New project texts, the rule 10 exception, Out of scope / After the MVP updated. README: "Custom domain suffix (`.test`)" |

### Milestone 10 summary

Built:
- Domain suffix in Settings › Web proxy (`.localhost` by default). Unsafe suffixes are refused (HSTS-preloaded, real TLDs, `.local` and other special ones). Changing it asks for confirmation with the list of renamed domains and aliases; routes keep answering the `.localhost` twins, Adminer follows.
- DNS server inside the core on 127.0.0.1:53 (UDP and TCP), only while a custom suffix is set: A → 127.0.0.1 for `<name>.<suffix>`, REFUSED for everything else.
- NRPT rule: state read from HKLM without admin rights; Set up / Remove start one elevated `cmd.exe` (`reg.exe import` or `reg.exe delete`, then `sc.exe control Dnscache paramchange`) through a single UAC prompt, and only when the rule has to change. The command is shown with Copy for running by hand.
- Node DNS preload and log Hints know the suffix; New project and Services use it.
- Tests: unit tests for suffixes, renames, DNS packets, the `.reg` file and rule states; snapshots `dns` and `suffix`; real tests `nslookup_gets_127_0_0_1_on_port_53` and `real_dns_rule` (Windows 11 resolved `.test` at once after one prompt); the server-side `*.localhost` matrix still passes.

Left:
- Windows 10 and Windows Home: check that the NRPT rule works there.
- Port 53 taken by something else (Docker, WSL, ICS on 0.0.0.0:53 was fine here): only the error is shown; no other port is possible because NRPT rules use port 53.
- Antivirus check of the elevated command (Defender, VirusTotal) before a release, with the release build (owner).
- The server-side matrix with `.test` names (PHP curl, file_get_contents, curl.exe) while the rule is set up; Node is covered by the preload.

## Milestone 11: config of each database instance

Not in the spec, which keeps database options in Settings for all instances. The owner asked on
2026-12-02 to give every MySQL, MariaDB and Redis instance its own config and to remove the
Database instances card from Settings. Done when: two instances of the same engine run with
different options set in dialog 2.8 or in their override file, the options show in
`SHOW VARIABLES` and `CONFIG GET`, and an override cannot move the port, data folder or logs.

What the code does today (checked on 2026-12-02):
- `my.ini` (from `assets/templates/my.ini`) and `redis.conf` (written in `runtime/shared.rs`) are
  rewritten on every start, so a hand edit is lost.
- Settings › Database instances has four fields, but only `innodb_buffer_pool_size` and `sql_mode`
  are used, for every instance. `start_on_open` is unused (each instance has its own checkbox on
  2.1) and `backup_before_drop` is unused (a drop always backs up first; Import has its own option).

Decisions (owner, 2026-12-02):
- A few common fields per instance in a dialog, plus one override file per instance for
  everything else, like a project's PHP tab and `php.override.ini`.
  - MySQL and MariaDB: `innodb_buffer_pool_size`, `sql_mode`, `max_allowed_packet`,
    `max_connections`.
  - Redis: `maxmemory`, `maxmemory-policy`, Persistence (RDB as today, AOF, or off) and
    Password (`requirepass`).
- Override file: `<data>\etc\instances\<instance>\my.override.ini` or `redis.override.conf`.
  PenDevo creates it once and never rewrites it. Its first lines say that the file overrides the
  config of this instance, that it is loaded on every start of the instance, and which options
  PenDevo keeps for itself; then a few commented examples.
- The generated file includes the override **in the middle**: the options above come first, then
  `!include` (MySQL, MariaDB) or `include` (Redis), then the lines PenDevo must keep. The last
  value read wins, so an override cannot change them.
  - Kept after the include in `my.ini`: `basedir`, `datadir`, `port`, `bind-address`,
    `pid-file`, `log-error` (and `[client]` port and host).
  - Kept after the include in `redis.conf`: `bind`, `port`, `dir`, `logfile`, `daemonize no`,
    and `requirepass` (so the password is set only in the dialog, where PenDevo knows it).
- Only the override file can be opened from the app (button "Open my.override.ini" /
  "Open redis.override.conf", in the editor from Settings). The generated `my.ini` and
  `redis.conf` get no button.
- Redis password (`requirepass`), empty by default:
  - Stored with the instance in `instances.json` as a `Secret`, like MySQL passwords.
  - The graceful stop (`redis-cli shutdown`) passes it through the `REDISCLI_AUTH` environment
    variable, never on the command line, so Redis still saves `dump.rdb` before it exits.
  - Any other PenDevo call to `redis-cli` uses the same variable.
  - The connection box shows `redis://:<password>@127.0.0.1:<port>` and the password as its own
    row with Copy, like the MySQL rows.
- Dialog 2.8 "Instance config", opened from a new **Config** button on the instance page (2.1):
  the fields with a "changed" chip and Reset (the default is PenDevo's value), the override file
  button with a hint, and a footer that says saving restarts this instance when it runs, with
  Cancel and **Save and restart** (just **Save** when it is stopped).
- Settings: the Database instances card and `DatabaseSettings` are removed. On the first load after
  the update, a non-default `innodb_buffer_pool_size` or `sql_mode` from the old settings is copied
  into the config of every existing MySQL and MariaDB instance; then the old keys are dropped.

| Step | What | Status |
|---|---|---|
| 11.1 | Core: `InstanceConfig` on `Instance` (serde defaults, so old `instances.json` files load), the Redis password as a `Secret`, validation (sizes, `max_connections` range, policy names, password without spaces or line breaks); move the two old Settings values into existing instances; remove `DatabaseSettings` and its callers. Unit tests for defaults, validation and the move | ✅ Done: `databases::config`; Settings › Network and logs sits alone on the last row until 11.4 |
| 11.2 | Config generation: `my.ini` template and `redis.conf` from the instance config, the include in the middle, the override file created once with its header comment. Snapshot tests for every catalog version, with and without an override and a password | ✅ Done: real MySQL 8, MariaDB 10.6 and 12.3 and Redis start with it; `REDISCLI_AUTH` for the graceful stop is in too |
| 11.3 | Engine: `Command::SetInstanceConfig` (save, regenerate, restart when running, error when invalid); `InstanceView` carries the config and the override path; Open the override file; `REDISCLI_AUTH` for the graceful stop; the connection string and password row for Redis | ✅ Done: `PasswordChange` (Keep, Clear, Set), `Command::OpenInstanceOverride` creates the file first; a running Redis gets a new service so its stop still uses the old password |
| 11.4 | UI: remove the Settings card and close the gap in 4.1; Config button on 2.1; dialog 2.8. Design: `design/screens/2.8-instance-config.html` (MySQL and Redis variants), `design/INDEX.md`, the 4.1 HTML without the card; preview screenshots compared with the renders | |
| 11.5 | Real tests: MySQL, MariaDB and Redis start with fields and an override (`SHOW VARIABLES`, `CONFIG GET`); an override that sets `port` or `datadir` changes nothing; a broken override leaves a clear error in the instance log; Redis with a password stops gracefully and keeps a key written just before the stop | |
| 11.6 | Docs: section L in `docs/design-updates.md`, the Settings and Databases texts in the spec, this plan and the milestone summary | |

## Milestones 12 to 15: planned after milestone 11

Asked for by the owner on 2026-12-02. Each one gets its own detailed plan (decisions, steps,
design screens) agreed with the owner before work starts; the notes below are only the scope.

### Milestone 12: local HTTPS
- PenDevo creates its own root CA once (key kept in `<data>`, protected with DPAPI) and adds it
  to the current user's Trusted Root store after the user agrees (Windows shows its own prompt).
- A certificate per project domain (and its aliases), signed by that CA, made when needed.
- The Web proxy listens on 443 as well and serves each project over HTTPS; HTTP stays.
- Open: Firefox (its own store), Node's own CA list (`NODE_EXTRA_CA_CERTS`), removing the CA,
  works with the custom domain suffix of milestone 10.

### Milestone 13: PostgreSQL
- A new engine next to MySQL, MariaDB and Redis: catalog entries (EDB zip builds, SHA-256),
  `initdb` on first start, graceful stop with `pg_ctl stop -m fast`.
- Databases, users, backups (`pg_dump`) and import (`psql`) like the SQL engines; the instance
  config of milestone 11 (`postgresql.conf` with an override include).
- Open: an admin role like `pendevo_admin`, the Adminer driver, connection strings for
  templates (Laravel `DB_CONNECTION=pgsql`).

### Milestone 14: share over cloudflared
- `cloudflared` as a component (download on user action, HTTPS, SHA-256).
- Share on a running project starts a quick tunnel (`trycloudflare.com`) to its proxy site and
  shows the public URL with Copy and Stop; the tunnel stops with the project and with PenDevo.
- Open: the Host header and absolute URLs (WordPress siteurl, Laravel APP_URL), named tunnels
  with the user's own Cloudflare account, a warning that the project is public.

### Milestone 15: PHP extensions in the UI
- A list of the extensions each PHP build ships (`ext\php_*.dll`), with on/off per project in
  the PHP tab, written into the generated `php.ini`.
- Open: defaults for new projects in Settings, extensions that need extra DLLs, PECL builds
  (like the Xdebug download) for extensions PHP does not ship.
