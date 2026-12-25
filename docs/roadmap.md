# PenDevo roadmap after the MVP

The MVP plan (`docs/plan.md`) was closed on 2026-12-02. This file plans and tracks the work
after it. Milestone numbers go on from the MVP plan.

How work is done here:
- Each milestone gets a detailed plan before any code: what it is for, the decisions agreed with
  the owner (with the date), the steps, the design screens and the real tests. A milestone
  below with only a scope still needs that plan.
- A milestone is done when its "Done when" check passes, including the real tests on Windows.
- After every change: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and the tests of the modules the change touches. `cargo test --workspace` runs once at the end
  of the milestone (owner, 2026-12-06).
- Design changes go in `docs/design-updates.md`, as during the MVP.

| # | Milestone | Status |
|---|---|---|
| 11 | Config of each database instance: fields in a new dialog 2.8, an override file per instance, Redis password; the Database instances card leaves Settings. Agreed on 2026-12-02 | ✅ Done (2026-12-02) |
| 12 | Local HTTPS: a PenDevo root CA (like mkcert) trusted in the user's certificate store, a certificate per project domain, served by the Web proxy | ✅ Done (2026-12-02) |
| 13 | PostgreSQL as a database engine. Agreed on 2026-12-02 | ✅ Done (2026-12-02) |
| 14 | Share a project over the internet with a Cloudflare tunnel (`cloudflared`). Agreed on 2026-12-02 | Done |
| 15 | Turn PHP extensions on and off in the UI, and install common PECL extensions (redis, imagick, apcu) as DLLs. Agreed on 2026-12-02 | Done |
| 16 | Tray icon: the window can close to the tray, a right-click menu for projects and services, Windows notifications while the window is hidden; the app icon. Agreed on 2026-12-02 | Done |
| 17 | MongoDB as a database engine | ✅ Done (2026-12-04) |
| 18 | Meilisearch as a search engine | ✅ Done (2026-12-04) |
| 19 | RabbitMQ | Dropped (owner, 2026-12-04): little used with PHP and Laravel, and it needs Erlang |
| 20 | Caddy as a web server, and FrankenPHP | Dropped (owner, 2026-12-04): Caddy adds little next to Apache, Nginx and local HTTPS; the FrankenPHP Windows build is new |
| 21 | Windows PATH for components: choose which PHP, Node.js, Composer and other builds the user's own terminals find. Agreed on 2026-12-02 | Done |
| 22 | CLI like ddev, so AI tools can manage projects: `pendevo-cli.exe`, called `pendevo` on PATH. Plan agreed on 2026-12-05 | ✅ Done (2026-12-05) |
| 23 | User guide on GitHub, done last: how to use PenDevo, with a section on adding components and PHP extensions by hand. Widened by the owner on 2026-12-04; plan proposed on 2026-12-09 | Built (2026-12-09); the walk-through in the app is left to the owner |
| 24 | Settings in tabs: the Settings cards are grouped into four tabs. Asked on 2026-12-03; plan agreed on 2026-12-03 | Done |
| 26 | Faster builds and a faster app start: the core's test files in one test binary, no debug info for dependencies in dev builds, then what slows the app start. Agreed on 2026-12-03 | ✅ Done |
| 27 | Self-update: Check for updates finds a newer PenDevo release and PenDevo updates itself (replaces the plan of an online component catalog, dropped on 2026-12-03: new component versions come with new PenDevo releases). Asked on 2026-12-03. Owner decisions (2026-12-03): PenDevo checks GitHub Releases once a day by itself (a change to the spec's "network only on user action" rule, for this one request); a newer release shows "Update and restart" and "Skip this version"; the download is checked by its SHA-256 only (no extra signature); on 2026-12-05 minisign signing was planned and then dropped the same day (final): releases are built only by GitHub Actions and checked by SHA-256 against a manifest in the same release, see the milestone 27 section | ✅ Done |
| 28 | Older component versions where the source publishes official hashes (Node.js 10+ first, then Composer, Bun, MariaDB), Node fixes for old and new Node, and a fresh built-in catalog. Agreed on 2026-12-03; done before 27 | ✅ Done |
| 29 | PHP projects with Node.js: New project offers an optional Node.js version for every PHP template (None by default; Laravel requires one; Existing folder with package.json suggests one); npm install on start when package.json exists; Laravel runs npm install and npm run build once at creation and no longer runs Vite (the owner runs npm run dev in a terminal); a terminal icon next to Share on running rows opens a terminal with the project's PHP, Composer and Node; a warning with Remove when public/hot is left by a stopped Vite. Bun is not offered for PHP projects (owner, 2026-12-03). No Laravel version choice: Composer picks the newest Laravel the PHP runs | ✅ Done |
| 30 | Databases linked to projects: a multi-select "Start with" of database instances in New project and on the project page; starting a project starts its linked instances first and waits for them; Start when PenDevo opens covers them. Agreed on 2026-12-03; after 28, before 27 | ✅ Done |
| 25 | Installing components: nothing ticked or picked by default, the Install button only once something is chosen, Cancel stops every step, the Web proxy asked for at start. Agreed on 2026-12-03 | Done |
| 34 | Security review: a deep check of PenDevo's risks and their fixes, cross-checked with outside security skills and tools; after 35 (maintainability review), before 23 (user guide) (owner, 2026-12-05). Asked on 2026-12-05 | ✅ Done (2026-12-08) |
| 35 | Maintainability review: split very long files by purpose, merge repeated code, consistent names and comments; no change in behaviour, every test passes before and after each step. Asked on 2026-12-05; after 27, before 34 | ✅ Done (2026-12-06) |
| 37 | Project check: PenDevo tells when a project no longer matches its folder (missing or empty folder, another framework, web root or index missing, PHP or Node.js not fitting the code, config files missing or pointing at missing databases, package.json or its start script gone, another package manager, the app listening on another port) and says where; it only reports, never fixes. Asked on 2026-12-06; after 36, before 34 | ✅ Done (2026-12-07) |
| 36 | End-of-life marks that do not go stale, and a very old PenDevo that can still update itself: the last day of support stored in place of a fixed flag, an update contract with checks and tests from the first release, a notice when PenDevo is very old. Asked on 2026-12-06; after 35, before 37 and 34 | ✅ Done (2026-12-06) |
| 38 | Catalog refresh before the first release: check every component for new versions, update `assets/catalog.json` (and the other data files), then release. Asked on 2026-12-07; after 34 (security review), the last step before the first release is tagged | ✅ Done (2026-12-09): v0.1.0 released |
| 39 | Parked folders, like Valet or Herd 'park': every direct subfolder of a parked folder is a project, so a folder made by hand or by `git clone` shows up by itself. Asked on 2026-12-07 | ✅ Done (2026-12-07) |
| 40 | Start order on a slow disk: light services first, database instances one at a time, projects last; longer waits; a stopped project starts when its link is opened. Asked on 2026-12-08 | ✅ Done (2026-12-08) |
| 41 | Fixes found while planning the guide: the app, the core and the CLI made to agree (domains, aliases, default web server, import defaults, permanent delete, twin clash, log size, collation). Asked on 2026-12-09; before 23 | ✅ Done (2026-12-09) |
| 42 | The app and the `pendevo` command agree, part 2: the differences and risks found by two reviews of the app against the CLI, each checked by a separate agent (safety, edits made at the same time, confirmations, help text, results, paths). Agreed on 2026-12-09; after 41, before 23 | ✅ Done (2026-12-09; 42.13 deferred) |
| 44 | No live reload on admin paths: a per-project list of path prefixes whose pages get no live reload, with defaults for WordPress and Joomla (design updates BX 12). Asked and drawing approved on 2026-12-14 | ✅ Done (2026-12-14) |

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
| 11.4 | UI: remove the Settings card and close the gap in 4.1; Config button on 2.1; dialog 2.8. Design: `design/screens/2.8-instance-config.html` (MySQL and Redis variants), `design/INDEX.md`, the 4.1 HTML without the card; preview screenshots compared with the renders | ✅ Done: Config button on 2.1, dialog 2.8 (`dialogs/instance_config.rs`), designs 2.8 and 2.8b, Network and logs across the last row of 4.1 |
| 11.5 | Real tests: MySQL, MariaDB and Redis start with fields and an override (`SHOW VARIABLES`, `CONFIG GET`); an override that sets `port` or `datadir` changes nothing; a broken override leaves a clear error in the instance log; Redis with a password stops gracefully and keeps a key written just before the stop | ✅ Done: `tests/real_instance_config.rs`, 3 tests pass (MySQL 8.4, MariaDB 12.3, Redis 8.12) |
| 11.6 | Docs: section L in `docs/design-updates.md`, the Settings and Databases texts in the spec, this plan and the milestone summary | ✅ Done |


### Milestone 11 summary

**Built**
- `InstanceConfig` on every instance (`databases::config`), with validation and the move of the
  two old Settings values; the Database instances card and `DatabaseSettings` are gone.
- `my.ini` and `redis.conf` from the instance config, with the override file read in the
  middle; the override file is created once with its header.
- `Command::SetInstanceConfig` (a running instance restarts; Redis gets a new service so its
  stop still uses the old password), `Command::OpenInstanceOverride`, `REDISCLI_AUTH` for the
  graceful stop, the Redis connection string and Password row.
- Dialog 2.8 and the Config button on 2.1; designs 2.8 and 2.8b; design updates L.

**Tests:** unit tests for defaults, validation, the move, config generation (snapshots) and the
engine command; snapshot tests 2.8 and 2.8b; real tests in `real_instance_config.rs`: two
instances of one engine with different options (`SELECT @@…`, `CONFIG GET`), an override that
sets `port`, `datadir` or `requirepass` changes nothing, a broken override names the option
in the instance log, Redis with a password saves on stop and keeps its key.

**Found along the way**
- Redis 8 does not stop at an unknown option in the config file with a "Bad directive" on the
  console; it writes "Unresolved Configuration(s) Detected" to `redis.log` and exits.
- MySQL 8.4 with an unknown option in the override is reported as "did not become ready in
  time" after the start timeout rather than as an early exit; the error log names the option.
- The owner tested the release build by hand on 2026-12-02.

## Milestones 12 to 23: scope

Asked for by the owner on 2026-12-02. Each one gets its own detailed plan (decisions, steps,
design screens) agreed with the owner before work starts; the notes below are only the scope.

Order of the work left (owner, 2026-12-04): the PostgreSQL follow-up of 28.5 first (EDB's
official hashes for the other PostgreSQL entries, 18.7 build 2), then milestone 22 (CLI), then
33 (MCP server), then 27 (self-update), then 23 (user guide) last. Nothing started yet;
milestone 22 needs its plan agreed first. Update (2026-12-05): the PostgreSQL follow-up is done (8b77d00) and the milestone 22 plan is agreed. New order (2026-12-05): 22, then 34 (security review), then 33 (MCP server), then 27 (self-update), then 23 (user guide) last. Changed by the owner later on 2026-12-05: 22 is done; next 27 (self-update), then 34 (security review), then 23 (user guide) last; 33 (MCP server) is on hold while the owner decides whether the CLI is enough. Later on 2026-12-05: 33 is dropped; order is 27 (self-update), then 35 (maintainability review), then 34 (security review), then 23 (user guide) last.

### Milestone 12: local HTTPS

Plan written and agreed on 2026-12-02. Done when: after
one Set up, `https://<project>.localhost` (and a custom suffix such as `.test`) opens in Edge
and Chrome with no warning for PHP and Node projects, hot reload works over `wss://`, PHP curl
and Node fetch on the server side reach another project over HTTPS, and Remove takes the CA out
of the Windows store and the HTTPS routes out of the proxy.

What the code has today (checked on 2026-12-02):
- The Web proxy is Nginx (`assets/templates/nginx-proxy.conf`, one route file per project
  from `services::proxy::site_conf`), HTTP only, on 127.0.0.1:80. The official Nginx Windows
  builds include the SSL and HTTP/2 modules.
- PHP's `curl.cainfo` and `openssl.cafile` point at the bundled `cacert.pem`.
- `ring` is already in `Cargo.lock` (through `rustls` and `ureq`).

Decisions (owner, 2026-12-02):
1. **Certificates are made in Rust with `rcgen` on its `ring` backend**: no new native build
   step and no `openssl.exe`. (Alternative: the Windows CNG certificate APIs, with no new crate
   but much more `unsafe` code.)
2. **One PenDevo root CA per data folder**, valid 10 years, its private key saved encrypted with
   DPAPI in `<data>\certs\ca.json` next to `ca.pem` (never plain on disk). It is trusted in the **current
   user's** Root store with `CertAddEncodedCertificateToStore`: Windows shows its own
   "Security warning" dialog, no UAC. (Alternative: the machine store, which needs UAC.)
3. **One certificate per project**, for its domain, its aliases and their `.localhost` twins,
   valid 2 years and made again when names change or less than 30 days are left. Its key sits
   next to it in `<data>\proxy\certs` because Nginx must read it. No `*.localhost` wildcard:
   browsers refuse wildcards that sit right under a top-level name.
4. **HTTPS is one switch in Settings › Web proxy**: Set up HTTPS (makes and trusts the CA, then
   turns it on) and Remove. While it is on, every project answers on both HTTP and HTTPS; the
   Open buttons and links use `https://`. HTTPS port 443 by default, changeable; a port taken by
   something else shows the error and the owner can pick another (the URLs then carry the port).
5. **No HTTP to HTTPS redirect** (owner, 2026-12-02): both work; apps that need HTTPS redirect
   themselves. A global switch can come later if it is missed.
6. **Server side trusts the CA too**: PHP gets a `cacert.pem` with the PenDevo CA appended;
   Node and Bun processes and PenDevo terminals get `NODE_EXTRA_CA_CERTS`.
7. **Firefox** reads the Windows store through `security.enterprise_roots.enabled` (on by default
   on Windows); PenDevo does not write Firefox's own store. Check by hand; the README says what
   to do if it is off.
8. **No mixed content.** The proxy sends `X-Forwarded-Proto: https`, and the project's own web
   server turns it into `HTTPS=on` for PHP (FastCGI param on Nginx, `SetEnvIf` on Apache), so
   WordPress, Laravel and plain PHP see HTTPS without trusting proxies. Node and Bun dev servers
   build their hot reload address from the page, so it becomes `wss://`.

Steps:

| Step | What | Status |
|---|---|---|
| 12.1 | Core `certs` module: make the CA and project certificates (`rcgen`), DPAPI for the CA key, renew rules. Unit tests: names in the SAN, validity, renew, a damaged key file | ✅ Done: `certs` module; certificates checked with webpki as a TLS client would |
| 12.2 | Windows store: add, find and remove the PenDevo CA in the current user's Root store (`platform::windows`); its state in the Snapshot (none, made, trusted). Real test that adds and removes a throwaway CA | ✅ Done: `platform::windows` store calls, `certs::trust_state`; `real_cert_store.rs` passed with both Windows dialogs answered Yes. The Snapshot state comes with the engine in 12.5 |
| 12.3 | Proxy: a `listen 443 ssl` server per project with its certificate, `X-Forwarded-Proto`, `wss` upgrade; `HTTPS=on` in the project web servers for PHP; snapshot tests with HTTPS on and off | ✅ Done: `services::proxy::Listen`, HTTP and HTTPS in one server block per route, `Host $http_host` with `X-Forwarded-Host` and `-Port`; a route with no certificate yet stays on HTTP; `real_config.rs` passes `nginx -t` with real certificates. TLS handshakes are checked in 12.6 |
| 12.4 | Server-side trust: the combined `cacert.pem` for PHP, `NODE_EXTRA_CA_CERTS` for Node, Bun and terminals | ✅ Done: `certs::php_trust_file` (`<data>\certs\cacert-with-pendevo.pem` while `ca.pem` exists) and `NODE_EXTRA_CA_CERTS` for project processes and terminals; checked for real in 12.6 |
| 12.5 | Engine and UI: Settings (Set up HTTPS, Remove, HTTPS port, state), `https://` links on projects; design screens and `design/INDEX.md` | ✅ Done: `engine::https` (Set up, Remove, a certificate per route before every proxy write), `HttpsView` in the Snapshot, `https_port` in Settings, Local HTTPS in Settings › Web proxy (design 4.1, preview `https`), Open and Copy URL use `https://` while it is on |
| 12.6 | Real tests: Nginx serves each project over HTTPS with a certificate the CA signed (checked with a TLS client); PHP curl and Node fetch between projects; Remove. Mixed content (owner asked): PHP (plain, WordPress, Laravel), Node (Next.js, Vite) and Bun (Vite on Bun, a `Bun.serve` app) pages opened over HTTPS in headless Edge with its console logged: no "Mixed Content" message, every asset URL https or relative, hot reload upgrades over `wss://`, PHP sees `$_SERVER['HTTPS']` | ✅ Done: `real_https.rs`, 2 tests pass. Remove is covered by the engine tests and `real_cert_store.rs`; a hand-written `Bun.serve` app was not added (Vite on Bun covers Bun) |
| 12.7 | Docs: design updates M, README (HTTPS, Firefox), this roadmap and the summary | ✅ Done |

### Milestone 12 summary

**Built**
- `certs`: the PenDevo CA (rcgen on ring, key encrypted with DPAPI), project certificates with
  their renew rules, the Windows root store calls (current user, no UAC), the PHP CA file and
  `NODE_EXTRA_CA_CERTS`.
- The proxy serves every route on HTTP and HTTPS in one server block; a route whose certificate
  is missing stays on HTTP. Project web servers pass `HTTPS=on` to PHP for HTTPS requests. The
  proxy now forwards `Host` with its port (`$http_host`) plus `X-Forwarded-Host` and `-Port`.
- `engine::https`: Set up and Remove on a worker thread, a certificate for each route before
  every proxy write, stale certificates deleted. Settings › Web proxy › Local HTTPS; Open and
  Copy URL use `https://`.

**Tests:** unit tests (certificates checked with webpki, renew rules, damaged files, the PHP CA
file), engine tests, snapshot tests (`nginx.conf`, `httpd.conf`, proxy routes, Settings
preview `https`), `real_config.rs` (`nginx -t` with real certificates),
`real_cert_store.rs` (Windows store, two dialogs), `real_https.rs` (Node and PHP curl over
HTTPS on Apache and Nginx; headless Edge on plain PHP, WordPress, Laravel, Next.js, Vite on
Node and Vite on Bun: no mixed content, hot reload on `wss://`).

**Found along the way**
- Laravel's Vite plugin loads the dev server from `http://127.0.0.1:5173`. Edge does not count
  loopback as mixed content, so the page works; no change made.
- A cold Edge profile can take more than six seconds to load the first page; the browser check
  waits for the load event.
- Firefox was not checked by hand; the README says how to turn on
  `security.enterprise_roots.enabled` if it warns.
- Owner testing on 2026-12-02 found two problems with a custom suffix, both fixed and checked
  by the owner on the release build:
  - Nuxt's loading page answered "Forbidden: this host is not allowed" on `.test`: the proxy
    now sends the `.localhost` name as `Host` on every Nuxt route.
  - WordPress redirected to the old suffix (its address is kept in the database). New
    WordPress projects get `WP_HOME`/`WP_SITEURL` from the request host; for older ones the
    suffix confirmation and the Domain field offer to add them to `wp-config.php` (backup in
    `<data>\backups\wordpress\`, removed after success; read-only kept). Covered by
    `real_templates.rs`.

**Left:** HTTP/2 on the proxy (needs Nginx 1.25.1 or newer for `http2 on;`), a global
"Redirect HTTP to HTTPS" switch if it is missed.

### Milestone 13: PostgreSQL

Plan written and agreed on 2026-12-02. Done when: a PostgreSQL instance of every catalog series
installs, starts, makes databases and users, backs up and imports, stops gracefully without
losing data, takes its config fields and override file like milestone 11, and opens in Adminer
and HeidiSQL.

What the code has today (checked on 2026-12-02):
- `databases::instance::Engine` has MySQL, MariaDB and Redis. `is_sql` means "managed through
  `pendevo_admin` with the `mysql` client"; the SQL in `databases::admin`, the runtime in
  `runtime::mysql` and `my.ini` in `services::mysql` are MySQL only.
- The MySQL catalog is a built-in list with SHA-256 computed by PenDevo (`sha256_source`
  `pendevo`). Adminer is the MySQL-only build (`adminer-6.3.1-mysql.php`).
- EDB publishes zip builds (`get.enterprisedb.com/postgresql/postgresql-<v>-1-windows-x64-binaries.zip`,
  330 to 390 MB each, pgAdmin 4 and StackBuilder included). Newest on 2026-12-02: 18.7, 17.12,
  16.16, 15.20, 14.25. No checksums are published.

Decisions (owner, 2026-12-02):
1. **Catalog: series 18, 17, 16, 15 and 14**, a built-in list like MySQL with SHA-256 computed
   by PenDevo. 14 is marked end of life (support ended in November 2026). One data folder per
   major version: a patch upgrade keeps the data, a major change needs a new instance (as MySQL
   series).
2. **Superuser `postgres` with `trust` on 127.0.0.1 and ::1**, no password, like an empty MySQL
   root; PenDevo uses it for its own work, so there is no `pendevo_admin`. Users PenDevo creates
   sign in with `scram-sha-256` passwords. The server listens on 127.0.0.1 only.
3. **Tools: the full Adminer build** (every driver) replaces the MySQL-only one, and Adminer's PHP
   loads `pgsql` and `pdo_pgsql`; **HeidiSQL** opens PostgreSQL too. pgAdmin 4, StackBuilder
   and the docs are left out when the zip is unpacked.
4. **Instance config: four fields** in dialog 2.8 (`shared_buffers`, `work_mem`,
   `max_connections`, `log_min_duration_statement`); everything else in
   `<data>\etc\instances\<instance>\postgresql.override.conf`, read with `include_if_exists` in
   the middle of the generated `postgresql.conf`, as in milestone 11.
   - Kept after the include: `data_directory`, `hba_file`, `ident_file`, `port`,
     `listen_addresses`, the log settings and `external_pid_file`.
   - `pg_hba.conf` is generated too and rewritten on every start.

Technical choices (Claude, to confirm while building):
- `initdb -U postgres -E UTF8 --locale=C`: no Windows locale names in the data folder, and the
  same sort order on every machine.
- `postgres.exe` runs under the supervisor like `mysqld` (not through `pg_ctl start`, which
  would leave a grandchild). Readiness is checked with `pg_isready`. Stop: `pg_ctl stop -m fast`,
  then the usual kill after the wait.
- PostgreSQL refuses to run with administrator rights; when PenDevo runs elevated the start
  fails with a clear message instead of the raw log line.
- Access of a user: "all databases" makes the user a superuser (settled in 13.2:
  `pg_write_all_data` cannot create tables in another owner's `public` schema from PostgreSQL 15
  on, so Laravel migrations would fail); "these databases" gives `ALL` on each database, its
  `public` schema and the tables and sequences already in it. Deleting a user hands what it
  owns to `postgres` first in every database.
- Backups stay `.sql.gz` (plain `pg_dump`, compressed by PenDevo); import reads `.sql`,
  `.sql.gz` and `.zip` through `psql -v ON_ERROR_STOP=1`. The MySQL collation rewriter is not
  used for PostgreSQL.
- Connection box: `postgresql://<user>:<password>@127.0.0.1:<port>/<database>` and Laravel
  `.env` lines with `DB_CONNECTION=pgsql`.

| Step | What | Status |
|---|---|---|
| 13.1 | Catalog and install: `ComponentKind::Postgresql`, the five releases with SHA-256, unpack without pgAdmin 4, StackBuilder and docs, required files and the `postgres --version` check; the Components row. Unit tests; a real install of one release | ✅ Done: `Release::skip` leaves folders out of the zip (an installed series takes 130 to 165 MB instead of about 1 GB); `real_postgres.rs` installs all five series |
| 13.2 | Core model: `Engine::Postgresql` (old `instances.json` files still load), the four config fields with validation, the PostgreSQL SQL (databases, users, access, password, drop), connection strings. Unit tests | ✅ Done: `databases::postgres` (SQL with `\connect` lines for `psql`), `Engine::is_mysql_family` for the MySQL-only paths, `PortRanges::postgresql` (5433; its Settings field comes with 13.6), the PostgreSQL fields in dialog 2.8, Add instance and the connection box (URL, `DB_CONNECTION=pgsql`) |
| 13.3 | Config generation: `postgresql.conf` with the include in the middle, `pg_hba.conf`, the override file created once with its header. Snapshot tests for every catalog series, with and without an override | ✅ Done: `services::postgres`; the generated file first includes initdb's own `postgresql.conf` from the data folder (time zone, locale) |
| 13.4 | Runtime: `initdb` on the first start, start under the supervisor, `pg_isready`, graceful stop with `pg_ctl`, adopt after a PenDevo restart, the elevated check; `psql` for SQL, database sizes, `pg_dump` backups and import | ✅ Done: `runtime::postgres`; `initdb -U postgres -E UTF8 --locale=C`, readiness through `pg_isready`, stop with `pg_ctl stop -m fast`; imports skip `CREATE DATABASE`, `ALTER DATABASE` and `\connect` lines and run as the database's user. Real tests start 18 and 14, keep data across a graceful stop, back up and import |
| 13.5 | Engine: the instance, database, user, backup and import commands for PostgreSQL; the full Adminer build with `pgsql` (an installed MySQL-only Adminer is replaced on the next Open); HeidiSQL arguments | ✅ Done: `SqlServer` holds a MySQL or PostgreSQL server in the instance entry; database commands pick the SQL builder by engine; imports into PostgreSQL run as the database's first user and skip owner and grant lines; HeidiSQL uses network type 8 |
| 13.6 | UI and design: PostgreSQL in Add instance (2.2), the instance page (2.1) and dialog 2.8 (a PostgreSQL variant); `design/INDEX.md`; preview screenshots compared with the renders | ✅ Done: new screens 2.1p and 2.8c; 2.2 and 4.1 updated (PostgreSQL segment, PostgreSQL port range); the Users card shows `postgres` instead of root and `pendevo_admin`; Create database hides character set and collation on PostgreSQL |
| 13.7 | Real tests (`tests/real_postgres.rs`): every series starts and stops gracefully and keeps a row written just before the stop; database, user and access; `postgres` without a password and a user with one; fields and override (`SHOW`), an override that sets `port` or `data_directory` changes nothing; backup and import round trip; Adminer signs in | ✅ Done: all five series pass in about 3 minutes; also the engine path, Adminer's `pgsql` sign-in and a re-attach after a PenDevo restart |
| 13.8 | Docs: design updates N, the spec texts on databases, README, this plan and the summary | ✅ Done |

### Milestone 13 summary

**Built**
- PostgreSQL 18, 17, 16, 15 and 14 in the catalog (EDB zips, SHA-256 computed by PenDevo),
  installed without pgAdmin, StackBuilder and docs; their own Components tab and Install group.
- `runtime::postgres`: `initdb` on the first start, `postgres.exe` under the supervisor with
  PenDevo's `postgresql.conf` and `pg_hba.conf` (`postgres` trusted on loopback, other users
  with scram-sha-256), `pg_isready` readiness, a graceful `pg_ctl stop -m fast`, SQL through
  `psql`, backups with `pg_dump`, imports through `psql` as the database's user with
  database switches, owners and grants skipped.
- The engine routes every instance, database, user, backup and import command to MySQL,
  MariaDB or PostgreSQL. Re-attach after a PenDevo restart works for PostgreSQL too.
- Config fields (`shared_buffers`, `work_mem`, `max_connections`,
  `log_min_duration_statement`) plus `postgresql.override.conf`.
- Adminer is now the build with every driver and loads `pgsql`; a MySQL-only Adminer is
  replaced the first time it opens a PostgreSQL instance. HeidiSQL opens PostgreSQL too.
- UI: the PostgreSQL segment in 2.2, a POSTGRESQL group and a `postgres` row on the
  Databases screen (2.1p), Create database without charsets, the config dialog 2.8c and a
  PostgreSQL port range in Settings (4.1).

**Tests:** unit tests (config files, name validation, SQL builders, the import filter with
`COPY` data), UI snapshots 2.1p and 2.8c, and `real_postgres.rs`: all five series (data kept
across a graceful stop, fields and override, an override that cannot move the port or data,
password sign-in, backup and import), the engine path on 17, Adminer's `pgsql` sign-in and a
re-attach.

**Found along the way**
- PostgreSQL refuses to run with administrator rights; the start error and the README say so.
- From PostgreSQL 15 on only the owner may create tables in another user's `public` schema,
  so a user with access to a database gets rights on its `public` schema, and "All databases"
  means superuser.
- EDB publishes no checksums for its zips.

**Left:** MongoDB; moving an instance to a new major version (`pg_upgrade`) stays manual: a
new instance and an import.

### Milestone 14: share over cloudflared

Plan written and agreed on 2026-12-02. Done when: a running project of each kind (plain PHP,
WordPress, Laravel, Next.js, Vite) opens from another network at a quick tunnel address and at a
named tunnel hostname, with links, assets and forms on the public address; the tunnel stops
with the project, with Stop sharing and with PenDevo.

What the code has today (checked on 2026-12-02):
- The Web proxy (Nginx) has one server block per project with its domain and aliases; it sends
  `Host`, `X-Forwarded-Proto`, `-Host` and `-Port`. Project web servers pass `HTTPS=on` to PHP
  for HTTPS requests. Next.js and Nuxt dev files get the `.localhost` twin as `Host` and
  `Origin` for names with another suffix; Vite gets the project's names in
  `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS` when it starts.
- New WordPress projects build `WP_HOME` from the request's host and scheme (design updates M.6).
- `cloudflared` publishes `cloudflared-windows-amd64.exe` (55 MB, a single exe) on GitHub
  releases, with a SHA-256 `digest` on every asset. Newest on 2026-12-02: 2026.11.2.

Decisions (owner, 2026-12-02):
1. **Quick tunnels and named tunnels.** A quick tunnel needs no account and gives a random
   `https://<words>.trycloudflare.com` that ends with the tunnel. A named tunnel uses the
   owner's Cloudflare account and a hostname on one of its domains.
2. **The app sees the public host.** The tunnel passes the visitor's `Host`; the proxy gets a
   server block for each public hostname that sends it to the project with
   `X-Forwarded-Proto: https`, so PHP sees `HTTPS=on` and WordPress (new projects), Laravel and
   plain PHP build links on the public address. Dev servers that answer only their own names
   (Next.js, Nuxt, Vite) get the `.localhost` twin as `Host` and `Origin`, as for a custom
   suffix.
3. **Laravel with Vite dev is not routed.** When a Laravel project has Vite's `public/hot` file,
   the Share dialog warns that visitors get no CSS or JS and says to run `npm run build` and stop
   Vite.
4. **The warning shows on every Share**: the dialog says the project is public on the internet
   while shared; there is no "don't ask again".
5. **Named tunnels log in from PenDevo.** Settings › Sharing › **Connect Cloudflare** runs
   `cloudflared tunnel login` (the browser opens, the user picks a domain). PenDevo then creates
   one tunnel `pendevo-<computer>`, adds a DNS route and an ingress rule per shared project, and
   runs one `cloudflared tunnel run` for all of them. The certificate and the tunnel credentials
   stay in `<data>\cloudflared\`.
6. **Hostname `<project>.<domain>`**, from the domain picked at login, editable in the Share
   dialog and remembered per project.
7. **Real tests with the owner's account**: the quick tunnel first (no account), then the owner
   logs in once on this PC for the named tunnel tests.

Technical choices (Claude, to confirm while building):
- `cloudflared` is a component (`bin\cloudflared\<version>\cloudflared.exe`), refreshed from
  GitHub releases like Mailpit, installed only on user action, checked against the GitHub
  digest. It runs with `--no-autoupdate`, logs to `<data>\logs\share\`, and stops with the
  project and with PenDevo (Job Object). A tunnel is not re-attached after a PenDevo restart.
- A quick tunnel's address is read from cloudflared's log; the proxy route is written and
  reloaded when it appears, and removed when the tunnel stops. The tunnel points at the proxy's
  HTTP port.
- Old WordPress projects without `WP_HOME` get the warning and the offer from design updates
  M.7 in the Share dialog.

| # | Step | Status |
|---|---|---|
| 14.1 | `cloudflared` component: catalog entry and GitHub refresh, Components tab and Install group, unit tests | ✅ Done: 2026.11.2 built in, the exe saved as `cloudflared.exe`; `real_share.rs` installs it and runs `--version` |
| 14.2 | Proxy share routes: a server block per public hostname with `X-Forwarded-Proto: https` and the dev-server Host rewrite; snapshot tests | ✅ Done: `<project>.share.conf` per shared project; hostnames checked before they are written; `real_config.rs` runs `nginx -t` on PHP and Node share routes |
| 14.3 | Quick tunnel in core: start, read the address, route, stop with the project, Stop sharing and PenDevo; Commands and Snapshot | ✅ Done: a real quick tunnel passes the visitor's `Host`; `real_share.rs` shares a PHP project through the engine at a `trycloudflare.com` address with HTTPS on, and the tunnel ends when the project stops |
| 14.4 | Named tunnel in core: login, tunnel create, DNS route, ingress config, one runner, disconnect | ✅ Done: the login runs without `cmd.exe` on its PATH so it cannot start a browser inside its job, and PenDevo opens the page itself; the domain comes from Cloudflare's zone API with the login token, or is typed in Settings; the runner starts again with a new ingress config when a named share starts or stops. `real_share.rs` connects the owner's account (`pendevo-mpc`, `xiutaku.com`) and serves a PHP project at `https://share-php.xiutaku.com` with HTTPS on and the public host; the share ends when the project stops |
| 14.5 | UI and design: Share in the ··· menu and the project header, Share dialog (1.8, 1.8b), the shared state in the row and header, Settings › Sharing (4.1); `design/INDEX.md`; previews compared with the renders | ✅ Done: Share in the ··· menu (row and project page), 1.8 and 1.8b, the Shared tag and bar in 1.1i, the Sharing card in 4.1; design updates O |
| 14.6 | Real tests (`tests/real_share.rs`): plain PHP, WordPress, Laravel, Next.js and Vite through a quick tunnel; the same with a named tunnel on the owner's account | ✅ Done: plain PHP through a quick tunnel and a named tunnel; WordPress, Laravel (built assets), Next.js and Vite on `*.xiutaku.com` opened in Edge with no loads from this computer, no plain `http://` and hot reload over `wss://` on the public host. The other kinds were not repeated on a quick tunnel: Cloudflare limits new quick tunnels per network (429), and both kinds go through the same proxy route |
| 14.7 | Docs: design updates O, the spec, README, this plan and the summary | ✅ Done |

### Milestone 14 summary

**Built**
- `cloudflared` as a component (GitHub releases, SHA-256 from the release digest), with its
  own Components tab and Install group.
- Proxy share routes: `<project>.share.conf` per shared project, one server block per public
  hostname with `X-Forwarded-Proto: https`, so PHP sees `HTTPS=on` and the public host;
  Node dev servers get the `.localhost` name as `Host` and `Origin`.
- Quick tunnels: one `cloudflared` per share, the `trycloudflare.com` address read from its
  log, the route added once it is known.
- Named tunnels: Connect Cloudflare (login, one tunnel `pendevo-<computer>`, the domain read
  from Cloudflare's zone API), a DNS record per hostname that never overwrites another record,
  one runner with an ingress rule per share, started again when shares change, and Disconnect.
- Shares end with Stop sharing, when the project stops and when PenDevo closes.
- UI: Share on the internet in the ··· menu, Share project (1.8, 1.8b) with the public warning
  on every share, the Vite dev server and old WordPress hints, the Shared tag and bar (1.1i),
  and Settings › Sharing (4.1).

**Tests:** unit tests (address and login URL parsing, the certificate token, the ingress
config, the tunnel name, the account file, share route snapshots), UI snapshots 1.1i, 1.8 and
1.8b, and `real_share.rs`: install, a quick tunnel that keeps the `Host`, a PHP project
through the engine on a quick tunnel and on the owner's domain, and WordPress, Laravel,
Next.js and Vite on the owner's domain in Edge.

**Found along the way**
- Cloudflare limits new quick tunnels per network (HTTP 429); the error now says to wait a few
  minutes.
- `cloudflared tunnel login` starts the browser itself; inside PenDevo's job that browser
  would close with the login, so the login runs without `cmd.exe` on its PATH and PenDevo
  opens the page.
- Laravel with Vite's dev server cannot be shared (its assets come from this computer); the
  dialog says to run `npm run build` and stop Vite.

**Left:** Disconnect cannot delete the DNS records (cloudflared has no command for it); a share
is not restored after a PenDevo restart.

### Milestone 15: PHP extensions in the UI

Plan written and agreed on 2026-12-02. Done when: the PHP tab lists every extension of the
project's PHP build with on/off, the generated `php.ini` follows it, and `redis`, `apcu` and
`imagick` install from the PHP tab on PHP 7.4 to 8.5, load in php-cgi and work in a real
project (Redis talks to a PenDevo Redis instance, APCu stores a value, Imagick writes a PNG).

What the code has today (checked on 2026-12-02):
- `php.ini` turns on a fixed list of 19 extensions when their DLL exists in `ext`, then
  OPcache; nothing else can be turned on except through `php.override.ini`.
- Xdebug is downloaded per PHP series from xdebug.org with its published SHA-256, into the
  build's `ext` folder, with a built-in list as fallback.
- The PHP for Windows PECL builds are at `downloads.php.net/~windows/pecl/releases/<ext>/<version>/`
  as zips (`php_redis-6.3.0-8.4-nts-vs17-x64.zip`), with no checksum file. On 2026-12-02 the
  newest stable releases have NTS x64 builds for every series from 7.4 to 8.5: redis 6.3.0,
  apcu 5.1.28, imagick 3.8.1. The imagick zip (28 to 31 MB) carries ImageMagick itself: the
  `CORE_RL_*` libraries, the `IM_MOD_RL_*` coders, `FILTER_*` and a `config` folder.

Decisions (owner, 2026-12-02):
1. **A pinned list.** PenDevo ships a table of URL and SHA-256 for each extension and PHP
   series, like the built-in Xdebug list. A newer extension release needs a PenDevo update.
2. **PHP 7.4 to 8.5**, with the newest extension release that has a build for each series.
3. **No defaults in Settings.** Bundled extensions keep today's list as their default; every
   other extension, PECL ones included, starts off; each project turns its own on or off.
4. **Installed PECL extensions can be removed.** Remove deletes the files from that PHP build;
   projects that had it on get it turned off.

Technical choices (Claude, to confirm while building):
- The project keeps only its changes from the default (`php.extensions`: name to on/off), so a
  new PenDevo default reaches projects that never touched it.
- The Components scan lists the extension DLLs of each PHP build; the PHP tab reads them from
  the snapshot, and a project whose build lacks a DLL it turned on shows "missing" for it.
- A PECL extension goes into its build like the Xdebug DLL: `php_<name>.dll` into `ext`, and
  for imagick the ImageMagick files (no `.pdb`) into `<php>\imagick\`. php-cgi and "Open
  terminal here" get that folder on PATH and `MAGICK_HOME`, so ImageMagick finds its coders.
- Install and Remove are tasks per PHP build; a running project that uses the build restarts
  its php-cgi when the user saves the tab, not on its own.

Steps:

| Step | What | Status |
|---|---|---|
| 15.1 | Core: `php.extensions` per project, the extension list of each PHP build in the snapshot, `php.ini` lines from both | ✅ |
| 15.2 | Core: the pinned PECL table, Install and Remove tasks, imagick's folder on PATH | ✅ |
| 15.3 | UI: Extensions in the PHP tab (design 1.3h), Install and Remove, design updates | ✅ |
| 15.4 | Real tests: redis, apcu and imagick on PHP 7.4 and 8.4 in a real project; docs and summary | ✅ |

### Milestone 15 summary

**Built**
- Each project turns extensions on and off; it stores only what differs from the default
  (PenDevo's usual 19 on, every other one off), so `php.ini` follows both the build and the
  project. OPcache stays on and Xdebug keeps its own switch.
- The Components scan lists the extension DLLs of every PHP build, and which PECL extensions
  PenDevo can add to it, in the snapshot.
- A pinned list of the PHP for Windows PECL builds of redis 6.3.0, apcu 5.1.28 and imagick 3.8.1
  for PHP 7.4 to 8.5 (NTS x64), with the SHA-256 taken on 2026-12-02. Install is a task that
  checks the hash and puts `php_<name>.dll` into `ext`; imagick's ImageMagick files (no debug
  symbols) go into `<php>\imagick\`, which php-cgi and the project's commands get on PATH with
  `MAGICK_HOME`. Remove refuses while a running project has the extension loaded and turns it
  off in the projects that had it on.
- UI: the Extensions card in the PHP tab (1.3h): a tick box per extension saved with the tab, a
  Turn off line for extensions the build lacks, and Install, Installing… and Remove rows for the
  PECL extensions.

**Tests:** unit tests (the `extension=` lines with a project's choices, the pinned list, the
imagick unpacking and removal, Remove turning the extension off in a project), the UI snapshot
1.3h, and `real_pecl.rs`: the real downloads into PHP 7.4.33 and 8.4.28, a project page on each
that writes to a PenDevo Redis server, keeps an APCu value and writes and reads a PNG with
Imagick; and the real removal of imagick with its libraries.

**Left for later**
- A newer extension release needs a new pinned list in a PenDevo update.
- Other PECL extensions (igbinary, mongodb, memcached and the like) can be added to the list the
  same way when someone asks.

### Milestone 16: tray icon and closing to the tray
Asked by the owner on 2026-12-02, after the app icon was added (`design/pendevo-icon-pack`).

Decisions agreed with the owner on 2026-12-02:
1. **Closing the window** follows a new setting, Settings › General › "When the window is
   closed": **Ask each time** (the default), **Keep running in the tray**, or **Stop
   everything and quit**. Ask shows Quit PenDevo? with three buttons (Keep running in tray,
   Stop all and quit, Cancel) and a "Don't ask again" tick that saves the choice. With
   nothing running but the Web proxy, Ask and Quit close at once, as before. Keep running in
   the tray hides the window and changes nothing else; the first time in a session a Windows
   notification says PenDevo is still running.
2. **Left click** on the tray icon shows the window (restored and in front).
3. **Right-click menu**: Open PenDevo (bold, the default), Projects ▸ (each project, ticked
   when running, "· crashed" after a crashed one; its own submenu with Open in browser,
   Restart and Stop, or Start), Services ▸ (database instances and Mailpit, ticked when
   running; Start, or Restart and Stop), Stop all projects, Quit PenDevo. Quit from the tray
   shows the window and stops everything without asking: the user chose Quit by name.
4. **While the window is hidden**, a crash (an error notice) shows a Windows notification
   from the tray icon instead of flashing the taskbar; clicking it shows the window, where the
   toast waits. The tooltip says what runs ("PenDevo · 3 projects running").
5. **The icon is always in the tray** while PenDevo runs. A second start of PenDevo shows the
   hidden window.
6. **Not in this milestone**: starting with Windows (the spec forbids background tasks that
   start themselves; a later milestone may add it as a visible, opt-in setting).

How it is built: the tray icon, its menu and notifications use `Shell_NotifyIconW` and
`TrackPopupMenu` from `crates/core` (rule: core owns every Windows API call), on a thread with
its own hidden window like the session-end watcher; no new crate. The menu is built from the
latest snapshot each time it opens; its choices become ordinary commands. The window is
hidden and shown with `ShowWindow` on PenDevo's own top-level window.

| Step | What | Status |
|---|---|---|
| 16.1 | App icon: `pendevo.exe` carries `pendevo.ico`; the window and taskbar use the small drawing | ✅ Done |
| 16.2 | Setting "When the window is closed" (core settings, Settings › General, design 4.1) | ✅ Done |
| 16.3 | Core: tray icon thread (icon, tooltip, notification, menu, Explorer restarts), show and hide PenDevo's window | ✅ Done |
| 16.4 | Core: the menu from the snapshot and its commands; tooltip and crash notifications | ✅ Done |
| 16.5 | App: close to the tray, Quit PenDevo? with three buttons and Don't ask again, Quit from the tray; a second start shows a hidden window | ✅ Done |
| 16.6 | Real test: the tray icon is added, its tooltip and notification change, and it is removed | ✅ Done |
| 16.7 | Docs: section R in `docs/design-updates.md`, this plan and the milestone summary | ✅ Done |

Done when: with "Keep running in the tray", closing the window leaves projects running and
the icon in the tray; the menu starts and stops a project and a database instance; a crash
while hidden shows a notification; Quit from the tray stops everything and exits; a second
start shows the window; the real test passes.

**Summary (2026-12-02).** Built: the close setting and the three-button Quit PenDevo?; the
tray icon in `crates/core/src/platform/windows.rs` (icon, tooltip, notifications, menu,
Explorer restarts, show and hide of PenDevo's window by title); the menu, tooltip and crash
notifications from the snapshot in `crates/core/src/tray.rs`, with unit tests; the real test
`crates/core/tests/real_tray.rs`. Checked by hand: closing with Keep running in the tray
hides the window and PenDevo keeps running; a second start shows it again. Left to check by
hand: the right-click menu on a real project and instance, and a crash notification while
hidden. Left for later: starting with Windows (milestone note 6).

### Milestone 17: MongoDB
Order (owner, 2026-12-04): milestone 17 now; milestone 27 (self-update) comes before 23.
Plan written on 2026-12-04. Done when: a MongoDB instance of every offered series installs,
starts, makes databases and users, backs up and imports with one click each, stops gracefully
without losing data, turns auth on and off, links to projects (Start with), opens in Compass when
Compass is installed, and a PHP project reads and writes it through the `mongodb` extension.

Checked on 2026-12-04:
- `downloads.mongodb.org/current.json` lists every server series (9.0, 8.3, 8.2, 8.0, 7.0, and
  6.0, 5.0, 4.4) with a SHA-256 per Windows zip; a zip is about 800 MB (8.0.38).
- mongosh: `downloads.mongodb.com/compass/mongosh.json` (SHA-256; about 63 MB). Database Tools:
  `downloads.mongodb.org/tools/db/release.json` (SHA-256; about 46 MB).
- The `mongodb` PHP extension: GitHub releases of mongodb/mongo-php-driver carry Windows zips for
  PHP 8.1 to 8.6 (NTS and TS) with a SHA-256 digest per asset; PHP 7.4 and 8.0 need an older
  release from the PHP for Windows PECL folder.
- GUI: mongo-express (Node, MIT) and Adminer's alpha MongoDB driver were looked at; the owner
  chose Compass instead.

Decisions (owner, 2026-12-04):
1. **Auth off by default**, listening on 127.0.0.1 only, with a switch in the instance config to
   turn it on.
2. **GUI: Compass, not bundled.** The instance page suggests installing MongoDB Compass (a link to
   its official download page); when Compass is installed, an Open in Compass button opens it
   with the instance's connection string.
3. **Backups in this milestone, one click**: Back up and Import work like the SQL engines; the
   user never has to think about Database Tools: the first Back up or Import downloads them
   (a click is the user action) and carries on.
4. **The `mongodb` PHP extension** joins the pinned PECL list of milestone 15.

Technical choices (Claude, to confirm while building):
- Catalog: every series of current.json, newest patch each, refreshed by Check for new versions
  like MariaDB; end-of-life series marked and listed below the supported ones (section AD). Debug
  symbols are left out when the zip is unpacked if they make up the bulk. One data folder per
  series (featureCompatibilityVersion), like MySQL.
- mongosh installs with the first MongoDB instance (PenDevo needs it for databases, users and the
  graceful stop: `db.adminCommand({shutdown: 1})`).
- `mongod.exe` under the supervisor with a generated `mongod.cfg` (YAML); a
  `mongod.override.yaml` per instance is merged in, except the keys PenDevo owns (port, bindIp,
  dbPath, log path). Config fields in dialog 2.8: auth, WiredTiger cache size, max connections,
  slow operation threshold.
- With auth on, PenDevo keeps an admin user of its own (like `pendevo_admin`) for its work.
- Backups: `mongodump --archive --gzip` to `<db>-<date>.archive.gz`; Import reads
  `.archive.gz`, `.archive` and a `mongodump` folder zipped.
- Connection details: `mongodb://127.0.0.1:<port>/<db>` (with user and password when auth is
  on) and Laravel `.env` lines for mongodb/laravel-mongodb (`DB_CONNECTION=mongodb`, `DB_URI`).
- A MongoDB port range in Settings (from 27018, so a MongoDB already on 27017 is left alone).

| Step | What | Status |
|---|---|---|
| 17.1 | Design: MongoDB in Add instance (2.2), the instance page (databases, users, Backups, connection details, the Compass box in both states), dialog 2.8 for MongoDB with the auth switch, the port range in Settings; owner approves | ✅ Done (526c392), approved 2026-12-04: screens 2.1m, 2.1mb, 2.2m, 2.8m, 2.2 and 4.1d changed, section AI. Decisions: + Create user hidden while auth is off; cacheSizeGB defaults to 1 (MongoDB alone would take about half the RAM); Backup per database row and Import in the table header like the SQL pages |
| 17.2 | Catalog and install: MongoDB server, mongosh, Database Tools, the PECL `mongodb` list; unit tests and a real install | ✅ Done (91570d0): kinds Mongodb, Mongosh, MongodbTools (Shell and Tools listed in the MongoDB tab, installed by PenDevo, newest only); 9.0, 8.3, 8.0, 7.0 supported, 8.2, 6.0, 5.0, 4.4 end of life (lifecycle table in the core); 8.0.38 installs at 78 MB (2.27 GB unpacked) without debug symbols, mongos, the old mongo shell and the VC installers; mongosh.json had a wrong SHA-256 for 2.14.3, so the Shell list comes from the GitHub releases of mongodb-js/mongosh (decided by Claude); PECL mongodb 2.5.10 (GitHub digests) for PHP 8.1 to 8.6 and 1.20.1 (SHA-256 computed by PenDevo) for 7.4 and 8.0 |
| 17.3 | Core model: `Engine::Mongodb`, config fields and override merge, connection strings, port range; tests | ✅ Done (1a82d43): services/mongodb.rs (mongod.cfg merged with mongod.override.yaml; owned keys kept, even dotted), databases/mongodb.rs (URL, .env), Engine::has_databases, saphyr 0.4.1 for YAML; with auth on and no project user, URLs fall back to pendevo_admin like root and postgres (Claude) |
| 17.4 | Runtime: first start, readiness, graceful stop, re-attach, auth on and off, databases and users through mongosh, backups and import with Database Tools fetched on first use; tests | ✅ Done (827826a): runtime/mongodb.rs; readiness by mongosh ping; Database Tools read the password from a temporary config file; PenDevo's mongosh keeps its own settings in <data>\run\mongosh with telemetry off; Create database makes an empty `_pendevo` collection; a start with auth on and no working pendevo_admin starts once without auth to make it |
| 17.5 | Engine and Compass: commands, Start with links, Compass detection and Open in Compass; tests | ✅ Done (0df8da9): Command::OpenCompass, snapshot `compass`; detection in %LOCALAPPDATA%\MongoDBCompass, Program Files\MongoDB Compass and the uninstall entries (fake paths only, hand check by the owner); Claude: mongosh is downloaded only on Add instance or a Start click (Start on open and a project start fail with a message to click Start); with auth on, the password is in Compass's command line (MongoDB offers no other way; local only); Compass needs MongoDB 7.0+, so older series show no Open in Compass |
| 17.6 | UI for 17.1's screens; previews and snapshots | ✅ Done (71a2c4b): previews 2.1m, 2.1mb, 2.2m, 2.8m, 4.1d; titles use the series ("MongoDB 8.0") like other engines; with auth off Create database hides its user box and notes the empty `_pendevo` collection |
| 17.7 | Real tests: every series starts and stops keeping data; databases, users, auth; backup and import round trip; a PHP project with the `mongodb` extension | ✅ Done (3b6d534): 9 real tests; 9.0, 8.3, 8.0, 7.0 and 4.4 start in about 2 s and stop in about 1 s keeping data; PHP 8.6 (2.5.10), 8.0 and 7.4 (1.20.1) read and write with a project user |
| 17.8 | Docs and the milestone summary | ✅ Done (aa3c0a6): design updates AI.10-16, spec, README |

### Milestone 17 summary

Closed 2026-12-04. MongoDB is the fifth database engine: series 9.0, 8.3, 8.0 and 7.0 (8.2,
6.0, 5.0 and 4.4 listed as end of life), installed without debug symbols (78 MB for 8.0), its
own port range from 27018 and a data folder per series. Auth is off by default (127.0.0.1 only)
and a switch in Config turns it on with PenDevo's own `pendevo_admin`; three config fields plus
`mongod.override.yaml`. Databases, users, Backup and Import work like the SQL engines; mongosh
comes with the first instance and Database Tools with the first Backup or Import, both newest
only. Compass is the user's own install: a Get Compass link, or Open in Compass for 7.0 and
newer. The PECL `mongodb` extension covers PHP 7.4 to 8.6. MongoDB instances link to projects
(Start with). Real tests: every supported series and 4.4, config and override, auth, backup and
import, PHP pages on 8.6, 8.0 and 7.4, re-attach.
Left: Open in Compass is checked only with fake paths (owner to check by hand); mongosh.json
had a wrong SHA-256, so the Shell list comes from GitHub; moving data to a new series is a new
instance plus Backup and Import.
- A new engine next to MySQL, MariaDB and Redis: catalog entries (the official Windows zip,
  SHA-256), its own port and data folder, graceful stop (`shutdown` through `mongosh` or
  `db.adminCommand`), the instance config and override file of milestone 11 (`mongod.cfg`).
- Databases and users like the SQL engines where it fits; backups with `mongodump` and
  `mongorestore` (MongoDB Database Tools, a separate download).
- Open: auth on or off by default, a GUI (Compass is a separate install), the connection
  string for templates.

### Milestone 18: Meilisearch
Plan agreed by the owner on 2026-12-04; designs approved the same day; done on 2026-12-04. Done when: a
Meilisearch instance installs, starts, serves the Laravel Scout `.env` lines, turns its master
key on and off, opens its dashboard, backs up to a dump and restores it, links to projects
(Start with), and a Laravel project with Scout indexes and searches through it.

Checked on 2026-12-04: GitHub releases of meilisearch/meilisearch carry
`meilisearch-windows-amd64.exe` (one file, about 353 MB, 1.59.0 on 2026-11-30) with a SHA-256
digest per asset. Releases come about monthly. A data folder normally opens only with the
version that wrote it: a new version needs a dump and import, or the experimental dumpless
upgrade of newer versions. Typesense was left out on 2026-12-02 (no native Windows build).

Decisions (owner, 2026-12-04):
1. **Master key off by default** (127.0.0.1 only), like MongoDB's auth; a switch in the
   instance Config turns it on, and PenDevo then makes a random key (a `Secret`). The
   connection box shows the URL and, when on, the key, and Copy .env gives the Laravel Scout
   lines (`SCOUT_DRIVER=meilisearch`, `MEILISEARCH_HOST`, `MEILISEARCH_KEY`).
2. **Backups are dumps**: Backup makes a dump (the dumps API) listed in the Backups card like
   the other engines. **Restore replaces all the instance's data**: it restarts the instance
   with `--import-dump`, after a red confirmation ("All data in this instance will be replaced").
   There is no per-index import.
3. **Versions like Git**: the built-in catalog has only the newest release; Check for new
   versions fetches the newest release of each of the three newest lines; the two older lines
   are marked end of life and listed below. One data folder per version line; moving to a new
   line is a new instance plus Backup and Restore (or the dumpless upgrade, if it proves
   reliable: decide while building).
4. **Dashboard**: an Open dashboard button opens Meilisearch's built-in mini dashboard at its
   address in the browser; nothing else to install.

Owner, 2026-12-04, after 18.3: a newer build of the same line (such as 1.59.0 to 1.59.1) starts
with `--upgrade-db`, one way (the older build then refuses the data, with a clear message);
moving to a new line stays Backup and Restore. The Components tab list scrolls in a frame like
the tab content's (design-updates AO.11).

Technical choices (Claude, to confirm while building): `Engine::Meilisearch` as a new kind
next to Redis (no databases or users; indexes are listed read-only with their document counts if
cheap); its own port range in Settings (7701 up, so a Meilisearch on 7700 is left alone);
`--env development` while the key is off; a graceful stop (Ctrl+Break or the supervisor's
usual stop; check what Meilisearch handles on Windows); the instance Config holds the master key
switch, the max indexing memory and threads; no override file unless Meilisearch reads a config
file (it reads `config.toml`: then `meilisearch.override.toml` merged like MongoDB's).

| Step | What | Status |
|---|---|---|
| 18.1 | Design: Meilisearch in Add instance, its instance page (indexes, connection box with key and Scout .env, Open dashboard, Backups card with Restore that replaces everything), dialog 2.8 with the key switch, the port range in Settings; owner approves | Done (c9d98eb): screens 2.1s, 2.1sb, 2.2s, 2.8s, changes to 2.2, 2.2m and 4.1d, section AO of `docs/design-updates.md`; approved by the owner on 2026-12-04 |
| 18.2 | Catalog and install: the exe from GitHub (digest), refresh with three lines, end of life marks; unit tests and a real install | ✅ Done (494d6b1): `ComponentKind::Meilisearch`, 1.59.0 in the built-in catalog, Check for new versions offers the newest of the three newest lines (two end of life), installs as `bin\meilisearch\meilisearch-<version>\meilisearch.exe`; `real_meilisearch.rs` passes. The Components and Install component tabs are left to 18.4 (a 17th tab does not fit at the smallest window) |
| 18.3 | Core model and runtime: `Engine::Meilisearch`, config and key, start, readiness (`/health`), graceful stop, re-attach, dumps and restore; tests | ✅ Done (17a0bf3): `Engine::Meilisearch` (port range from 7701, data in `data\databases\<instance>`), `config.toml` with `meilisearch.override.toml` merged, master key kept as a `Secret` and passed in `MEILI_MASTER_KEY`, always `--env development`, ready on `/health`, stop by ending the job (data kept, checked mid-indexing), re-attach, indexes from `/stats`, dumps as `dump-<date>-<reason>.dump`, Restore with Back up first and rollback; a newer patch of the same line starts with `--upgrade-db`. Engine commands for Backup and Restore are left to 18.4 |
| 18.4 | Engine, UI and Start with: commands, previews compared with the designs | ✅ Done (3068285): Meilisearch commands, instance page, dialogs, port range, Components tab with scrolling tab lists |
| 18.5 | Real tests (start and stop keeping data, key on and off, dump and restore, a Laravel Scout project searching) and docs; milestone summary | ✅ Done (b9593cc, 56f5699, 4dc16dd): 7 real tests pass; through the engine commands: Add instance, Stop and Start keeping data, the master key on, off and on again with the same key, Backup, Restore with Back up first, Restore from a file, a bad dump putting the data back, Restore on a stopped instance, Remove instance; 1.56.1 to 1.56.2 in Config upgrades the data (`--upgrade-db`) and 1.56.1 is then refused with a clear message; a Laravel project with laravel/scout 11.11 and meilisearch/meilisearch-php 1.17 on PHP 8.4 imports (`scout:import`) and searches through its page with the key on, a typo and a model saved later included. Preview variants 1.3js and 1.4ds; README, spec and manual test list Meilisearch |

### Milestone 18 summary

Closed 2026-12-04. Meilisearch is a search engine next to Redis: Components › Meilisearch
installs the one-file Windows build from GitHub (SHA-256 from the release digest; the built-in
catalog has 1.59.0, Check for new versions offers the newest of the three newest lines, the two
older ones end of life). An instance gets its own port range from 7701, a data folder per
instance, `config.toml` with `meilisearch.override.toml` merged, and runs in the development
environment so the dashboard keeps working. The master key is off by default (127.0.0.1 only);
the Config switch turns it on with a random key PenDevo makes and keeps while it is off. The
instance page lists the indexes with their document counts, gives the URL, the key and the
Laravel Scout `.env` lines, opens the dashboard, and has Backups as dumps of the whole instance
with Restore (Back up first, from a file, rollback when the import fails). A newer build of the
same line starts with `--upgrade-db`; a new line is a new instance plus Backup and Restore.
Instances link to projects (Start with) with a Connection details block on the project page.
Real tests: install, start and stop keeping data (also mid-indexing), re-attach, the key on and
off, dumps and restores at runtime and through the engine commands, the same-line upgrade, and
a Laravel Scout project searching with the key on.
Left: a dump that is not a dump fails inside Meilisearch on Windows with "The process cannot
access the file because it is being used by another process (os error 32)", which the toast
passes on as is (the data is put back correctly); the Start with list in New project at the
smallest window grows over the dialog title once six engine groups are listed (preview 1.4ds).

### Milestone 19: RabbitMQ
Dropped by the owner on 2026-12-04.
- A queue instance with the management UI. Open: it needs an Erlang/OTP runtime (a second
  component), the Windows zip layout, a graceful stop with `rabbitmqctl`, and its ports (AMQP,
  management).
- Memcached was left out by the owner on 2026-12-02 (no official Windows build).

### Milestone 20: Caddy and FrankenPHP
Dropped by the owner on 2026-12-04.
- Caddy as a third web server choice next to Apache and Nginx (a generated Caddyfile per
  project), and the base of FrankenPHP.
- The Web proxy stays on Nginx (owner, 2026-12-02): it is tested with websockets, hot reload
  and the custom suffix, and local HTTPS (milestone 12) uses PenDevo's own CA with Nginx, so
  PenDevo keeps control of the CA (DPAPI, asking before it is trusted, a clean removal).
- FrankenPHP as a PHP runtime (PHP built into Caddy, worker mode for Laravel Octane and
  Symfony). Open: the state of its Windows builds and which PHP versions they carry.

### Milestone 21: Windows PATH for components

Asked by the owner on 2026-12-02: choose which component builds the user's own terminals find,
so `php`, `node`, `npm`, `composer`, `mysql`, `psql`, `redis-cli` and the like work in any
terminal outside PenDevo. Done when: after picking PHP 8.4 and Node.js 24 on the new page, a
new terminal opened from the Start menu runs them (`php -v`, `node -v`, `npm -v`,
`composer -V`); switching to PHP 8.3 changes `php -v` in the next new terminal without a
second PATH edit; None takes the command away; a PHP from another folder that wins on PATH is
named on the page, and Remove from system PATH takes it away after one UAC prompt.

What the code has today (checked on 2026-12-02):
- PenDevo sets `PATH` only in the environment block of the processes it starts and in
  "Open terminal here" (`runtime::project::terminal_environment`, with a `composer.cmd` shim in
  the project's run folder). Nothing writes the user's or the machine's PATH.
- The one elevated command today is the DNS rule (`engine::dns_rule`, `run_elevated`).

Decisions (owner, 2026-12-02):
1. **Its own page in the sidebar**, "Terminal PATH", between Components and Settings: one row per
   command group with a version dropdown (None, or an installed build) and what a new terminal
   finds for that command today.
2. **Nothing goes on PATH by itself**: every slot starts at None, also after Install the basics.
   PATH changes only when the user picks a build on this page.
3. **Another PHP, Node.js and so on that wins** is named on the row ("C:\xampp\php wins in new
   terminals"). When it comes from the system PATH, **Remove from system PATH** removes that
   folder after one UAC prompt, like Set up of the DNS rule; the command is shown so it can be
   run by hand. When it comes from the user's own PATH, PenDevo moves its own folder in front
   (no prompt).
4. **MySQL and MariaDB share one slot** (both have `mysql`): picking one takes the other off.

How it is built (Rust decisions, explained by their effect):
- **One folder, added to the user PATH once.** `<data>\path\` holds one folder per slot
  (`php`, `node`, `bun`, `mysql`, `postgresql`, `redis`, `cloudflared`) and a `shims` folder.
  Each slot folder is a directory junction to the chosen build's folder (its `bin` where the
  programs live there), so the real `php.exe` and `node.exe` run with their own DLLs, and
  editors that ask for "the path to php.exe" get a real file. Switching a version only points
  the junction somewhere else; PATH itself is not touched again. Junctions need no admin
  rights. None removes the junction.
- **The user PATH** (`HKCU\Environment\Path`, no admin rights, its `REG_EXPAND_SZ` type kept)
  gets PenDevo's slot folders at its front while at least one slot is set, and loses them when
  every slot is None. After each change PenDevo broadcasts `WM_SETTINGCHANGE` ("Environment"),
  so terminals opened afterwards from the Start menu or Explorer see it; terminals and editors
  already open keep the old PATH, which the page says.
- **The system PATH always comes before the user PATH**, which is why a winner there needs
  decision 3. The page reads both (expanded) to find which folder answers each command.
- **PHP outside a project** has no project `php.ini`. PenDevo writes a CLI `php.ini` for the
  chosen build next to its `php.exe` (the default extensions, the CA bundle, imagick's folder),
  marked as PenDevo's; a `php.ini` there that PenDevo did not write is left alone and the row
  says so. Projects are not affected: php-cgi always gets its own `php.ini`.
- **Composer** is a slot too: `shims\composer.cmd` runs the chosen `composer.phar` on the PHP of
  the PHP slot (Composer's slot needs the PHP slot; the row says so).
- **Node.js**: `node`, `npm`, `npx` and `corepack` come from the build folder; global npm
  packages go to that version's own `global` folder as in projects, and that folder is on PATH
  too.
- **Removing a build** that a slot uses sets the slot to None. At start, a slot whose build is
  gone is set to None with a notice.
- Spec rule 10 (never elevated) gets a second exception: Remove from system PATH.

Commands per slot: PHP (`php`), Composer (`composer`), Node.js (`node`, `npm`, `npx`,
`corepack`), Bun (`bun`, `bunx`), MySQL or MariaDB (`mysql`, `mysqldump`, `mysqladmin`),
PostgreSQL (`psql`, `pg_dump`, `pg_restore`), Redis (`redis-cli`), cloudflared
(`cloudflared`).

| Step | What | Status |
|---|---|---|
| 21.1 | Core: `terminal_path` module: the slots and their commands, saved choices in settings, the junctions, the CLI `php.ini`, the Composer shim. Unit tests | ✅ Done: `terminal_path` module, `platform::windows::create_junction`, `Settings::terminal_path`; Node builds get `node_modules\npm\npmrc` so `npm -g` goes to the version's `global` folder |
| 21.2 | Core, Windows: read and write the user PATH (type kept), read the system PATH, `WM_SETTINGCHANGE`; which folder answers each command; the elevated Remove from system PATH. Unit tests on PATH strings | ✅ Done: `path_variable` (PATH text, which folder answers a command, the `.reg` file and `reg.exe import` command for the system PATH), `platform::windows` (`read_path_value`, `write_user_path`, `expand_environment`, `broadcast_environment_change`); the elevated run itself is wired in 21.3 |
| 21.3 | Engine: `Command::SetPathSlot`, `Command::RemoveFromSystemPath`, moving PenDevo's folder in front, a removed build clears its slot, the check at start; the Terminal PATH view in the Snapshot | ✅ Done: `engine::terminal_path`, `Command::SetPathSlot`, `PutPathFirst`, `RemoveFromSystemPath` (a `.reg` file imported through one UAC prompt), `TerminalPathView` in the Snapshot; slots are checked after every scan of `bin`, so a moved data folder gets its junctions again; a Settings save never changes the slots |
| 21.4 | UI: the sidebar item and page 5.1 (design `design/screens/5.1-terminal-path.html`, `design/INDEX.md`), preview compared with the render | ✅ Done: `ui/pages/terminal_path.rs`, the sidebar item on every screen and design, preview 5.1 and its snapshot test |
| 21.5 | Real tests: junction switching, the user PATH written and restored, a new `cmd.exe` with the environment from the registry runs `php -v`, `node -v`, `composer -V` | ✅ Done: `tests/real_terminal_path.rs` passes (PHP 8.4.28 and 8.3.37, Node.js 26.13.1, Composer 2.11.3); the user PATH is put back as it was, also on failure. Remove from system PATH (UAC) is left to a hand check |
| 21.6 | Docs: section S in `docs/design-updates.md`, the spec (screens, rule 10), this plan and the milestone summary | ✅ Done |

**Summary (2026-12-03).** Built: the Terminal PATH page (5.1) and its sidebar item; one
directory junction per slot in `<data>\path`, added once to the front of the user PATH while a
slot is set and removed when none is; a terminal `php.ini` next to the chosen `php.exe` (a
user's own `php.ini` is left alone); a `composer.cmd` shim on the PHP slot's build; `npm -g`
into each Node.js build's own `global` folder; which program a new terminal runs for each
row, with Remove from system PATH (one UAC prompt) and Put PenDevo first; a removed or
missing build leaves its slot. Tests: unit tests for the slots, junctions, PATH text and the
`.reg` file; engine tests; the UI snapshot 5.1; `real_terminal_path.rs` on the real user PATH
(PHP 8.4 and 8.3, Node.js, npm, Composer in a new `cmd.exe`). Changed from the plan: the by-hand
way to remove a system PATH folder is Windows › Edit the system environment variables rather
than a `reg.exe` line. Left to check by hand: Remove from system PATH with its UAC prompt, a
new terminal opened from the Start menu after a change, and Put PenDevo first. Left for later:
if the data folder moves, the old `<data>\path` folders stay on the user PATH next to the new
ones until removed by hand.

### Milestone 22: CLI
Asked for by the owner on 2026-12-02; plan agreed on 2026-12-05. Modelled on ddev, so that an AI
coding tool working in a project folder can start the project, read its details and manage it
by itself. Done when: in cmd, PowerShell and Git Bash, `pendevo start` run inside a project
folder starts that project (opening PenDevo in the tray when it is not running), `pendevo
describe --json` gives its URLs, ports, builds and linked databases, and `pendevo php -v` runs
the project's PHP.

Decisions (owner, 2026-12-05):
1. **A separate console program, `pendevo-cli.exe`, next to `pendevo.exe`.** `pendevo.exe`
   stays the app only. Checked on 2026-12-05: Git Bash (used by Claude Code and other AI tools on
   Windows) does not find a `pendevo.com`, so the `.com` trick was dropped.
2. **The command is called `pendevo` on PATH:** a new row "PenDevo command" on the Terminal PATH
   page, off by default, puts a copy of `pendevo-cli.exe` named `pendevo.exe` in
   `<data>\path\pendevo\` (inside PenDevo's own folders, already on the user PATH). PenDevo
   refreshes the copy at start when it differs from `pendevo-cli.exe` (after an update).
3. **When the app is not running, the CLI opens PenDevo hidden in the tray**, waits until it has
   loaded, then runs the command. Projects keep running after the command ends, as with a click
   in the app.
4. **Two parts**, both in this milestone (owner, 2026-12-05: part 2 right after part 1). Part 1: `list`, `describe`, `start`, `stop`, `restart`, `poweroff`,
   `logs`, `exec` with `php`, `composer`, `npm`, `node` shortcuts, `launch`, `version`,
   and `--json` on every command. Part 2 (planned after part 1): `db list/create/drop/import/
   export/backup`, `create`, `config`, `delete`, `share`.
5. **Starting a project starts the Web proxy** when it is installed but stopped, in the app too (owner, 2026-12-05).

Commands (ddev → PenDevo):

| ddev | PenDevo | Notes |
|---|---|---|
| `ddev list` | `pendevo list` | projects, database instances, Web proxy, Mailpit, with state and URL |
| `ddev describe` | `pendevo describe [project]` | URLs, ports, PHP/Node builds, linked databases with user and password, Start with, log paths |
| `ddev start/stop/restart` | `pendevo start/stop/restart [name] [--all]` | no name: the project of the current folder; a name can also be an instance or service |
| `ddev poweroff` | `pendevo poweroff` | stops everything; the app stays open |
| `ddev logs -f` | `pendevo logs [name] [-f] [--tail N]` | |
| `ddev exec`, `ddev php/composer/npm` | `pendevo exec -- <command>`, `pendevo php/composer/npm/node ...` | the project's own environment, as in its terminal |
| `ddev launch` | `pendevo launch [project]` | opens the browser |
| `--json-output` | `--json` | one JSON document on stdout, for AI tools and milestone 33 |

Rules for AI use: a command never asks a question (removing or dropping needs `--yes`); exit
code 0 on success and non-zero on failure; an error says what to do next; start and stop wait
until the project is Running, Stopped or Crashed (`--timeout`, default 120 s) and print the
last log lines of a crash.

Technical choices (Claude, to confirm while building): a new crate `crates/cli` (console
program; it parses arguments and prints, while `crates/core` keeps every Windows call and
process); the running app serves the CLI over a named pipe that only the same Windows user can
open, with JSON requests and answers and a protocol version; the app started by the CLI is not
in the CLI's job, so it outlives the command; `exec` and the shortcuts do not need the app and
run in the console they were typed in, passing the exit code back.

| Step | What | Status |
|---|---|---|
| 22.1 | Core: the command pipe served by the running app (current user only); requests for the list, a project's details, start/stop/restart waiting for the outcome, poweroff, log lines and follow; `pendevo.exe --tray` opens hidden in the tray. Unit and engine tests | ✅ Done: `command_pipe` module (JSON lines with protocol 1 on `\\.\pipe\PenDevo-<user SID>`, DACL for the user only, remote clients refused), the client in `command_pipe::client`, `--tray` hides the window after its first frame |
| 22.2 | `crates/cli` → `pendevo-cli.exe`: `list`, `describe`, `start`, `stop`, `restart`, `poweroff`, `launch`, `version`, `--json`, the project of the current folder, exit codes, opening the app in the tray and waiting for it | ✅ Done: `crates/cli` (lib + console bin, workspace member), exit codes 0-4 in `pendevo help`, `--json` as `{ok, command, exit_code, result, error}`; `command_pipe::launcher` finds `pendevo.exe` next to the command and opens it on its own (user's environment, outside the caller's job when allowed); tests against a test pipe server |
| 22.3 | `logs [-f] [--tail N]`, `exec -- <command>` and the `php`, `composer`, `npm`, `node` shortcuts in the project's environment | ✅ Done: `runtime::exec` in core (the project's terminal environment, programs resolved on its PATH, `.cmd`/`.bat` through `cmd.exe` with quoted arguments, `platform::windows::run_in_console` with inherited handles, Ctrl+C left to the child, its own job); the data folder found from the app next to the command (`launcher::app_paths`); `--project` before the tool or after `exec`; `logs -f --json` prints JSON lines; exit code of the command passed back; unit tests and `real_exec` |
| 22.4 | Terminal PATH row "PenDevo command" (the copy in `<data>\path\pendevo\`, refreshed at start), its design screen and preview; the release build makes both programs; design-updates entry | ✅ Done: `pendevo_command` module (copy with a `pendevo-app.txt` note naming the app, size and time compared first, a copy in use renamed to `.old`), `Command::SetPendevoCommand`, `engine::start_as`; the row is the first of 5.1 (off) and 5.1h (on), preview 5.1n without the CLI; design updates AQ; `scripts/check-release.ps1` checks `pendevo-cli.exe` next to `pendevo.exe`; real test `new_terminals_run_the_pendevo_command` |
| 22.5 | Real tests: a real app started by the CLI in the tray, start/describe/stop of a PHP project, `exec php -v`, `--json` output; `pendevo help` text. Hand check by the owner in cmd, PowerShell, Git Bash and an AI tool | ✅ Done: real test `real_cli` (copies of the debug `pendevo.exe` and `pendevo-cli.exe` in `target\tmp\real-cli` with their own data folder, `bin` a junction to the real-config builds; refuses to run while a PenDevo is open or `PENDEVO_HOME` is set): `list` opens the app hidden in the tray, `start` in the project folder starts the PHP project and its Redis, the URL answers through the Web proxy, `describe --json` (URLs, ports, PHP build, linked Redis), `logs --tail`, `php -v`, `composer -V`, `exec`, exit codes 7 and 4, `stop`, `poweroff`, and the app is closed at the end, also on failure. `pendevo help <command>` and `<command> --help` show each command's options, `--json` result and examples; the general help shows the JSON shape and examples. Error messages without a next step fixed. Left to the owner: `pendevo` in cmd, PowerShell, Git Bash and an AI tool; Ctrl+C on `logs -f` and on `exec`; `pendevo php artisan tinker` interactive; the window drawn after `--tray` when opened from the tray icon |
| 22.6 | Owner (2026-12-05): starting a project starts the Web proxy too when it is installed but stopped, in the app and in the CLI, so the project's URL answers; design-updates entry; engine tests | ✅ Done: `start_project` starts an installed, stopped proxy alongside the project (not one that is busy or restarting by itself; a failure is the usual toast and never fails the project), so the tray, Start when PenDevo opens, Restart and the CLI get it too; the pipe waits for a proxy that is still starting, and `start`/`describe` give `direct_url` and a `url_note` when the proxy is missing or not running; design updates AR; engine tests in `engine::links` |
| 22.7 | `pendevo db`: `list [instance]`, `create <name> [--instance I] [--user U [--password P]]` (no instance: the project's only Start with instance; a missing password is generated) printing the connection details and `.env` lines, `drop <name> --yes` (backup first, as in the app), `backup <name>`, `import <name> <file> [--no-backup] [--drop-tables]`, `export <name> <file>` | ✅ Done: new pipe requests answered from the Snapshot with the existing Commands (create waits for the notice, backup/import/drop/export follow their task; the backup path is the new file in the instance's backups folder); the instance is `--instance` or the project's only MySQL/MariaDB/PostgreSQL/MongoDB instance; Redis and Meilisearch get a clear error; `--charset`/`--collation` on MySQL and MariaDB; an export is a backup copied to a new `.sql.gz` (MongoDB `.archive.gz`) file; the connection details and Create database checks moved to core so the app and CLI share them; arg, output, core and pipe tests, real test `real_cli::the_db_commands_*` on MariaDB |
| 22.7a | `pendevo db backups [name] [--delete FILE]` (time, kind, size, path) and `pendevo db restore <name> (--latest | FILE) --yes [--quick]`. Safety in core, shared by the app and the CLI for restore, import with drop tables and drop (owner, 2026-12-05): (1) a safety backup first, which must succeed and read back whole, or nothing is touched; restore has no way to skip it; (2) the file to load is checked first (whole gzip, the right engine's dump); (3) a trial load into a temporary database (`<name>__restore_check`, dropped after), skipped by `--quick`; (4) a failed real load puts the safety backup back automatically; (5) the result names the safety backup and the undo command; the last 5 safety backups per database are kept, older ones removed, never the newest; (6) free disk space checked first; (7) `--yes` required, help says to restore, drop or import with drop tables only when the user asked; a warning when a running project uses the database. Also fix the indentation of `--instance` in `help db import` | Built (d5be0f6): safety layers in `databases/safety.rs`, shared by the app and the CLI; keep-5 pruning is new (there was none); import with drop tables accepts any SQL (phpMyAdmin, Adminer), restore needs a mysqldump/mariadb-dump, pg_dump or mongodump file; design-updates AS. ✅ Real MariaDB test `real_cli::the_db_commands` passed (2026-12-05) |
| 22.8 | `pendevo create`: no arguments in a folder that is not a project adds that folder (Existing folder), with `--template` and the New project choices (`--folder`, `--php`, `--web-server`, `--node`, `--js node\|bun VERSION`, `--domain`, `--port`, `--start-with`, `--command`, `--web-root`) and `--dry-run` (prints the choices, creates nothing); `pendevo create --list` for templates, builds and the default projects folder; missing builds are downloaded as in New project (the command is the user's action). Unknown folders (owner, 2026-12-05): Python, Go, Ruby and other folders are refused (exit 1, naming what was found); static HTML is served as static files; a Node folder without a dev or start script is refused unless `--command` is given; an unknown framework with a dev script is created with the PORT warning. `pendevo config [project]` prints the settings or changes `--php`, `--node`, `--bun`, `--web-server KIND@VERSION`, `--domain`, `--port`, `--start-with`, `--start-on-open`, `--command` ("8.3" = the newest 8.3.x): an installed build switches at once (a running project restarts only what changed); a build in the catalog is downloaded first; one not in the catalog is refused (exit 4) with the nearest builds and, when it exists upstream without a hash, the by-hand steps (unpack into `<data>\bin\...`, `pendevo components rescan`). Database versions: same line through config, another line by a new instance + export/import (written in help). `pendevo delete [project] --yes` does what Delete does in the app. exec and the tool shortcuts also run outside a project with the Settings › Defaults builds or `--php`, `--node`, `--bun`; new shortcuts `npx`, `bun`, `bunx`; help gets "A framework without a template" (Astro, SvelteKit, Remix, Symfony: scaffold with the tool, then `pendevo create` in the folder) | ✅ Done (44dab22): `command_pipe/projects.rs`, `templates/choices.rs`; real test `create_config_and_delete_work_on_installed_builds` passed (a running project switched PHP 8.5.13 → 8.6.0 and back); 2.7b "Back up first" ticked and greyed for a restore. Static HTML folders become PHP projects on Apache, as in the app (no static mode). Follow-ups in 22.8a: a PHP folder without composer.json must not list composer install; the by-hand steps then name `pendevo components rescan` |
| 22.8a | `pendevo components list [kind]` (installed, downloadable, end of life), `pendevo components install <kind> <version>`, `pendevo components rescan`; `pendevo ext list\|enable\|disable <name>` for the project's PHP extensions (as the PHP tab does); `pendevo components refresh [kind]`: one line per source as it finishes (`Node.js   1.2 s   2 new: 24.24.0, 22.22.1`, `up to date (newest …)` or `failed: <reason and next step>`), then `Checked N sources in T s: X new versions, Y failed`; `--json` gives one document with each source's kind, status, seconds, new versions or error; exit 1 when a source failed (the ones read are still saved). The catalog refresh reads one kind or all, and all sources at the same time (today one after another); install, config and `--node`/`--php` refresh only the missing kind once before giving up. Errors tell `not_found`, `source_failed` and `offline` apart, each with the next steps; help orders them for AI tools: a build already installed that the repo allows, then updating PenDevo, then installing by hand (ask the user first). Components page (owner, 2026-12-05): one Check for new versions for all kinds stays; while it runs the button says "Checking… 5 of 14" with Cancel, each kind's tab has a small spinner until its source is done, then "N new" (until the tab is opened), nothing when up to date, or a warning with the reason and Try again for that kind; a short notice at the end. Design screen and preview for the owner's approval | Built (559cd24): refresh by kind and all sources at once (full refresh 46.8 s → 27.2 s in a debug build; Node alone 0.5 s), `components` and `ext` commands, screens 3.2c and 3.2d (design-updates AT). ✅ 3.2c/3.2d approved by the owner (2026-12-05). Follow-up: find which source keeps a full refresh near 27 s |
| 22.9 | Set up from the repo (owner, 2026-12-05): `pendevo create` reads the folder to choose, and `--dry-run --json` gives each choice with where it came from (`"from": "composer.json require ^8.2"` or `"default"`): PHP from `config.platform.php`, `require.php`, `.php-version`, `composer.lock`; `ext-*` extensions turned on; Node from `.nvmrc`, `.node-version`, `engines.node`, `volta`, package manager from `packageManager` or the lockfile; Apache when `.htaccess` has rewrite rules; databases, Redis, Meilisearch and Mailpit from `.env.example` (`DB_CONNECTION`, `REDIS_HOST`, `MEILISEARCH_HOST`, `MAIL_HOST`) with versions from `docker-compose.yml` images. An existing instance of the same engine and a fitting version is reused, a new one made only when none fits; it goes in Start with and the database is created. `--write-env` copies `.env.example` to `.env` when there is none and writes `DB_*`, `REDIS_*` and `MAIL_*` (pointing at Mailpit), keeping `.env.bak` (also on `db create --write-env`). Help tells AI tools: use choices from the repo without asking; tell the user about defaults and how to change them; ask only when a needed build cannot be downloaded, when several instances fit, or when the repo needs something PenDevo does not provide. Framework steps (composer install, key:generate, migrate) are left to the AI | ✅ Done (592ba65): `templates/versions.rs`, `repo.rs`, `env_file.rs`; an installed build that fits is preferred; when several instances fit, create is refused until `--start-with` names one; real test passed. A full refresh went from 27 s to 3.5 s: windows.php.net's IPv6 address hung about 13 s per request on this PC, so the downloader tries IPv4 first. Owner, 2026-12-05 (built in 22.10): Laravel's own `.env.example` always has `REDIS_HOST` and `MAIL_HOST`, so Redis counts only when `CACHE_STORE`, `CACHE_DRIVER`, `SESSION_DRIVER`, `QUEUE_CONNECTION` or `BROADCAST_CONNECTION`/`BROADCAST_DRIVER` is `redis`, `composer.json` requires `predis/predis`, or Docker Compose runs a redis image, and mail goes to Mailpit only when `MAIL_MAILER` (or `MAIL_DRIVER`) is `smtp`; a missing extension or a service PenDevo does not provide is a warning only (the project is created, exit 0, listed in `warnings`) |
| 22.10 | `pendevo share [project] [--host NAME]` (a quick tunnel, or a named one when Cloudflare is connected) printing the public URL, `pendevo share --stop`. Sharing needs `--yes` (owner, 2026-12-05): without it nothing happens and the message says the project would be open to anyone with the URL; help tells AI tools to share only when the user asked; `--stop` needs no `--yes` | ✅ Done: `command_pipe/share.rs` sends the app's StartShare/StopShare and waits for the public URL (`--timeout`, default 120 s; a share with no URL by then is stopped); refusals name the next step (start the project, start the proxy, install cloudflared, connect Cloudflare for `--host`); without `--host` it is always a quick tunnel; a project shared already keeps its URL (`already_shared`); `warnings` for Vite's dev server and a fixed WordPress address; `list` shows SHARED AT and `share_url`. The 22.9 decisions above built here. Real tests `real_cli::share_gives_a_public_url_and_stop_ends_it` (skips offline or without cloudflared) and `create_sets_a_laravel_like_repo_up_from_its_own_files` passed. Owner, 2026-12-05: without `--host` a share stays a quick tunnel even when Cloudflare is connected; the own domain is used only with `--host`, since it creates DNS records (said in `pendevo help share`, 22.11) |
| 22.11 | `start` returns only once the project's URL answers HTTP (bounded by `--timeout`); real tests for part 2, including an Astro site (scaffolded with `pendevo npm create astro`, then `pendevo create` and `start`, its `.test` URL answering); help text; `pendevo help ai` prints a short block for an AI tool's instructions (the user pastes it where they like, for example their global CLAUDE.md; PenDevo writes no file into projects) (owner, 2026-12-05); the Milestone 22 summary; the full suite | ✅ Done: `command_pipe/http_check.rs`; a started or restarted project counts as running once its own server and then the Web proxy (when it runs) give any HTTP answer to `GET /` with its domain as Host, within `--timeout`; otherwise exit 1 with the last log lines and the next step (`pendevo logs`, a longer `--timeout`, or the direct address when only the proxy is silent); a crash or stop meanwhile ends the wait at once. `pendevo help ai` prints a Markdown block (use pendevo and `--json`, exit codes, `create --dry-run --json` first, report `warnings`, share only when asked, ask before restore, drop, import with drop tables and delete); help reviewed (`Next:` lines, start and restart name the HTTP wait, share without `--host` is always a quick tunnel). Real test `real_cli::an_astro_site_scaffolded_with_npm_answers_once_start_returns` (`pendevo --node 24 npm create --yes astro@latest astrocli -- --template minimal --install --no-git --skip-houston --yes`, then `create` and `start` on `astrocli.test`, the page fetched through the Web proxy at once; skips offline); all 6 `real_cli` tests and `cargo test --workspace` pass |
| 22.12 | Changes made outside an open edit (owner, 2026-12-05): a project page, the Instance config dialog and Settings keep a copy of the settings as they were when opened; while there are unsaved edits and the real settings change (the pendevo command, the tray, another page), a band shows at once at the top naming each changed setting with old → new value, with **Keep my edits** (the band goes; Save then writes the edited version) and **Load the new values** (owner, 2026-12-05: reloads every setting from the real ones, drops all unsaved edits, the loaded values become the page's new starting copy, and Save is no longer lit). With no unsaved edits the page just shows the new values. A core function lists the differences between two settings (shared by the app and the CLI); the copy is taken again after the page's own Save, so a Save is never seen as an outside change. Design screen and preview for the owner's approval | ✅ Done: `setting_changes.rs` in the core lists the differences of two projects, two Settings or two instances (named as the page names them, builds by version), used by the band and by `pendevo config --json` (`changed`: "Runtime › PHP: 8.3.28 → 8.4.15"); the project page, Settings and Instance config keep their starting copy, take a change at once when there are no unsaved edits and show the band otherwise; the page's own Save is waited for (Settings: up to 5 s) and becomes the new copy; Settings leaves out what other pages keep in the file (Projects filters, folded groups, Terminal PATH, pendevo command, Mailpit build); the Quit dialog's "Don't ask again" no longer edits an open Settings draft (it shows in the band instead) |
| 22.13 | The app's Start waits for HTTP too (owner, 2026-12-05): after Start (and Restart, and Start with) a project shows **Starting** until its URL answers HTTP (any status, the same check as `pendevo start`), then Running. Owner, 2026-12-05 (designs approved with one change): when it does not answer within the start timeout it is not stopped and not Crashed; it keeps running (as after `pendevo start`) and shows Running with an amber warning "No HTTP answer from http://<domain> after 120 s · View log" in the row and on the project page, plus a log line; PenDevo keeps checking and the warning goes once the page answers. Design screen and preview for the owner's approval, together with 22.12 | ✅ Done: `engine/http_wait.rs`; `http_check.rs` moved from `command_pipe` to the core so the engine and the CLI share it; `ProjectView.http` (`HttpCheck::Waiting` shows as Starting, `NotAnswering` as Running with the warning); a thread asks the project's own server, then the Web proxy when it runs, every 0.5 s within the start timeout (Node tab, default 120 s, also for PHP projects) and every 3 s after it, until the answer, a Stop or a new start; PenDevo's own lines go into the dev server's log or the web server's console log. Only Start, Restart and Start with wait; a restart of changed processes after Save does not. The CLI treats the app's wait as running and makes its own check as before, so `pendevo start` behaves as in 22.11 |
| 22.14 | Instead of an MCP server (owner, 2026-12-05): `pendevo help --json` prints every command with its arguments, options, examples and the fields of its `--json` result in one JSON document, so an AI tool reads the whole command map in one call; a **Copy AI rules** button on the Terminal PATH page copies the text of `pendevo help ai`. Design screen and preview for the owner's approval | ✅ Done: `crates/cli/src/help_json.rs` reads every command's help text (usage forms, option and argument lines, `--json result:`, `Next:`, `AI tools:`, examples) ; `help --json` prints a short map on one line (about 17 KB; a test keeps it under 20 KB): per command its usage, one-line summary, `needs_yes`, options (name, value, default, short meaning) and result field names, the seven tools as one entry, plus the exit codes and shared options, in the usual envelope; `help <command> --json` gives the full part (arguments, result shape, notes, next, AI rules, examples, help text). Tests: every topic is in the map, every example parses to its own command (an exhaustive match on the parser's commands), every option of a usage line has its line; help texts gained the missing option lines. The `help ai` text moved to the core (`pendevo_command::AI_RULES`) and names `help --json`; Copy AI rules sits under the PenDevo command row while it is on (5.1h, design updates AV), "Copied" for 2 s. Waiting for the owner's approval of 5.1h |

**Summary (2026-12-05).** Built: `pendevo-cli.exe` next to `pendevo.exe`, put on PATH as
`pendevo` by the "PenDevo command" row of Terminal PATH; it talks to the running app over a
named pipe only the same Windows user can open, and opens PenDevo hidden in the tray when it
is not running. Part 1: `list`, `describe`, `start`/`stop`/`restart` (waiting for Running,
Stopped or Crashed, a project also until its URL answers HTTP, with the last log lines of a
crash), `poweroff`, `logs [-f] [--tail]`, `launch`, `version`, `exec` and the `php`,
`composer`, `npm`, `npx`, `node`, `bun`, `bunx` shortcuts in the project's terminal
environment (or the default builds outside a project). Part 2: `db list/create/drop/backup/
backups/restore/import/export` with the safety layers shared with the app (a checked safety
backup, a trial load, automatic undo, keep-5 pruning), `create` from a template or an
existing folder with the choices read from the repo (`--dry-run --json` with where each came
from, `--write-env`), `config`, `delete`, `components` and `ext`, and `share` (needs
`--yes`). Starting a project also starts an installed Web proxy, in the app too. Every
command takes `--json`, never asks a question, exits 0-4 and names the next step;
`pendevo help ai` gives the rules to paste into an AI tool's instructions (copied by Copy AI
rules on the Terminal PATH page) and `pendevo help --json` the whole command map in one JSON
document read from the text help, in place of an MCP server. Tests: unit, pipe
and engine tests, and the `real_cli` tests (PHP project with Redis, MariaDB databases,
create/config/delete, a Laravel-like repo, a quick-tunnel share, an Astro site). The project page,
Settings and Instance config notice changes made elsewhere while they have unsaved edits
(a band with Keep my edits and Load the new values, from a core list of differences that
`pendevo config` uses too), and the app's Start, Restart and Start with show Starting
until the project's URL answers HTTP, then Running; a project with no answer within its
start timeout keeps running with a warning while PenDevo keeps checking. Left: the owner's
hand check of `pendevo` in cmd, PowerShell,
Git Bash and an AI tool, Ctrl+C on `logs -f` and `exec`, interactive `pendevo php artisan
tinker`; the owner's approval of Copy AI rules on 5.1h.

### Milestone 23: User guide (last)
- Asked by the owner on 2026-12-02; widened on 2026-12-04 to a full user guide: how to use
  PenDevo (install and first start, projects and their templates, databases and the other
  instances, Start with, services, components, Terminal PATH, local HTTPS, sharing over
  cloudflared, the tray, Settings, backups and restores, the CLI and the MCP server), with the
  adding-by-hand part below as one of its sections. In the GitHub documentation (a `docs/`
  guide linked from the README), with screenshots, written once the other milestones are done
  so it describes the final app.
- Adding by hand (a section of the guide):
  - Components: copying a build into `bin\<kind>\<folder>` (PHP, Apache, Nginx, Node.js, MySQL,
    MariaDB, PostgreSQL, Redis and the rest), the folder names PenDevo recognises, Rescan, the
    "Needs attention" cases and how to fix them, and older PHP or Node.js builds that are not in
    the catalog.
  - PHP extensions: picking the right PECL build (the PHP series, NTS, x64, the compiler) from
    `downloads.php.net/~windows/pecl/releases/`, `php_<name>.dll` into `ext\`, Rescan, then the
    tick in the project's PHP tab; imagick's ImageMagick files into `<php>\imagick\` (libraries,
    coders, `config`, no `.pdb`); an example with imagick for a PHP version PenDevo's pinned
    list does not cover yet; that files added by hand are not checked against a SHA-256.
  - Removing what was added by hand, and what PenDevo will not touch.

**Plan (proposed 2026-12-09, after v0.1.0).** Decisions (owner, 2026-12-09): (1) the guide lives
in `docs/guide/` in the repository, several Markdown pages with an index; the README keeps a
short introduction, Install and Building, and links to the guide for the rest (its topic
sections move into the guide); (2) screenshots come from the app's design-preview mode with its
sample data (`--preview <screen> --screenshot`), so they look the same each time, can be taken
again by a script when a screen changes, and show no real folder or name; (3) English only. The
MCP server named in the scope was dropped (milestone 33), so it is left out; features added
after the scope are in: parked folders (39), the project check (37), self-update and the
"very old" notice (27, 36), start order and start on first visit (40), Settings tabs (24),
databases linked to projects (30), PHP projects with Node.js (29), Git (31), Bun. (4) **Every
feature is documented, down to the smallest** (owner, 2026-12-09), for example the PHP
extensions turned on by themselves from a project's `composer.json` `ext-*` requirements: a
feature list made from the code and the documents (step 23.0) drives the pages, and the check in
23.8 fails while any line of it has no place in the guide. (5) **The rules are documented
too** (owner, 2026-12-09): every rule PenDevo applies, above all when a project is created, with
what is refused, what PenDevo changes by itself and why. For example the project name and
folder, the domain and aliases (the suffix or `.localhost`), the template's needs (Laravel needs
Node.js; PHP and Node.js versions that fit the framework), ports and their ranges, database,
user and password names, what an Existing folder or a parked folder must contain. Each rule
comes from the code's checks and their messages, not from memory. (6) **Every unusual word is
explained** (owner, 2026-12-09): PenDevo's own words and the technical ones a PHP developer may
not know (parked folder, Start with, start page, project check, instance, component, service,
Web proxy, domain suffix, alias, local CA, Terminal PATH, share, NTS, PECL and the like) get a
short plain explanation with an example where they first appear on each page, and all of them
are in the glossary of the index, linked from the pages.

| Step | What | Status |
|---|---|---|
| 23.0 | **Feature list.** `docs/guide/features.md` (kept in the repository, not linked from the guide's pages): every feature PenDevo has, one line each, grouped by area, each with where it was found and the guide page and section that will explain it. Sources, all read in full: the spec, every section of `docs/design-updates.md`, every step line of `docs/plan.md` and `docs/roadmap.md` (dropped work left out), `docs/manual-test.md`, the README, and the code: every `Command`, every Settings field, every CLI subcommand and option, every template and what it does by itself (extensions turned on, `.env` written, npm install, Start with), every automatic behaviour in the engine (start order, restarts, retries, cleanups, checks, notices) and every warning or notice text the UI shows. A second part, **Rules**, lists every check the core, the UI and the CLI make on what the user types or picks (names, folders, domains, aliases, versions, ports, database and user names, passwords, files and folders PenDevo expects), each with its exact message, what is refused or changed by itself, and the reason; the project creation rules come first. A third part, **Words**, lists every term the guide will use that a PHP developer may not know, each with a one-line meaning and an example. A second pass checks the code against the list the other way: each `Command` variant, setting and CLI option is on it. The owner reviews the list before the pages are written | Built (77172fe): docs/guide/features.md with Features, Rules and Words - waiting for the owner's review |
| 23.1 | **Skeleton and screenshots.** `docs/guide/README.md` (the index: who the guide is for, the pages, a glossary of every term on the 23.0 Words list, each with a plain meaning and an example, for instance "Parked folder: a folder whose every direct subfolder PenDevo shows as a project, so a `git clone` into it appears by itself"); `scripts/guide-screenshots.ps1` takes every screen the guide uses from preview mode into `docs/guide/images/` (PNG, one width, small enough for the repository; a list in the script says which screen goes where). **The README becomes the front page** (owner, 2026-12-09), in this order: the PenDevo logo at the top (from `design/pendevo-icon-pack`), the name and a one-line tagline, small badges (latest release, Windows x64, licence); one large screenshot of the Projects page with several projects running on different PHP versions; "Why PenDevo" in five or six short lines that show only what PenDevo itself does well, never naming or comparing other tools (owner, 2026-12-09), led by the two the owner wants to promote: **built for AI coding tools** (the `pendevo` command: `pendevo create` reads the repository and picks PHP, Node.js, extensions and databases with where each choice came from, `--json` output, secrets kept out, Copy AI rules) and **no hosts file to edit** (`.localhost` names work on their own; a custom suffix such as `.test` is one Windows DNS rule set up once, PenDevo never runs as administrator); then local HTTPS without setup, each project on its own PHP, Node.js and ports, a stopped project that starts when its link is opened, sharing over the internet with a QR code; **highlights**, each a short heading, two or three lines and one screenshot: New project with its templates (1.4), the start page that opens a stopped project from its link (6.1, the "Starting…" page), the Databases page (2.1p), sharing a project with its QR code (1.1r), Components (3.2), Terminal PATH and the `pendevo` command for AI tools (5.1h); then Install in a few lines (download, SHA-256, "Windows protected your PC"), a three-step quick start, the list of guide pages, Building from source, Security (`SECURITY.md`) and the licence. Every other section of today's README moves into the guide, nothing dropped. The highlight screenshots come from the same script (the start page from its own HTML file rendered by `design/render.ps1`, since it is a web page and not an app screen) | Built (554840b): guide index and glossary (93 terms), scripts/guide-screenshots.ps1 with 11 pictures, new front README; old README sections moved to stub pages |
| 23.2 | **Getting started:** download and SHA-256 check, "Windows protected your PC", first start and the component install, the data folder, a first project opened in the browser, updates (the daily check, Update and restart, Skip this version, the "very old" notice) | Built (9cfcf5d): docs/guide/getting-started.md (Install, SmartScreen, SHA-256, first start, data folder, first project, updates) with three new pictures |
| 23.3 | **Projects:** "Rules when you create a project" first (from the 23.0 Rules list, with each message as the app shows it and how to get past it), then New project and each template (Blank PHP, Laravel, WordPress, Node.js frameworks, Bun, Existing folder), Node.js for PHP projects and npm run dev in the project terminal, old Laravel or old JS framework versions made in a Blank terminal (milestone 29 note), the project page tabs, domains and aliases (suffix or `.localhost`), calls between projects, local HTTPS and its CA, start on first visit and the start page, parked folders, the project check, Start with, sharing over cloudflared | Built (d86f666, 426068f, 49af5e9, 939f92f, 673e39a, 5746ebd): docs/guide/projects.md (the rules when you create a project, New project, templates, Node.js for PHP projects, old versions, the project list, menu and page tabs, domains and the DNS rule, calls between projects, local HTTPS, start on first visit, parked folders, the project check, Start with, sharing) with 25 new pictures in scripts/guide-screenshots.ps1 |
| 23.4 | **Databases and other instances:** MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Meilisearch; add an instance, its config, users and access, create and drop, backups, restore and import, Adminer and the connection strip (HeidiSQL, Compass), Mailpit, the start order on a slow disk | Built (docs/guide/databases.md: engines, instance list, start order on a slow disk, add instance, config and override files, remove, create and drop, users and passwords, backups, restore and import with the safety layers, Adminer and the connection strip, Redis, MongoDB, Meilisearch, Mailpit) with 14 new pictures in scripts/guide-screenshots.ps1 |
| 23.5 | **Components, services, Terminal PATH, the tray and Settings:** install and remove builds, Check for new versions, the Web proxy and Mailpit, which builds a terminal finds (and the `pendevo` command, Copy AI rules), closing to the tray and its menu, each Settings tab | Built (b4b358c, 1b00a63, 4810630, f915ff1, 65bdc27, 2caccd9): docs/guide/components-services-settings.md (components, install and remove builds, Check for new versions, Web proxy, Mailpit, Terminal PATH, the pendevo command, Copy AI rules, tray, closing, orphans and leftovers, toasts and shortcuts, the four Settings tabs) with 20 new pictures in scripts/guide-screenshots.ps1 |
| 23.6 | **The `pendevo` command:** what it is for (scripts and AI tools), each subcommand with an example, the exit codes, how secrets are kept out of its output | Built (50d3347): docs/guide/command.md (turn it on, when PenDevo is not running, the commands with examples, options, `--yes`, `--timeout`, `--json` and the exit codes, error kinds, secrets, help for AI tools); new glossary terms; features.md lines fixed; no new pictures (the Terminal PATH picture is reused) |
| 23.7 | **Adding by hand:** the section above (components, PHP extensions with the imagick example, removing) | Built (02612db): docs/guide/adding-by-hand.md (components by hand, Needs attention, older builds, catalog.extra.json, PECL and imagick, no SHA-256, removing); no new pictures |
| 23.7a | **App fixes found while writing the guide** (owner, 2026-12-09: fix the app before 23.8). Each item is checked on the code first; one not real is noted. (1) Folder warnings per the spec (data folder or projects folder inside OneDrive or Dropbox, with spaces, with non-ASCII characters, or a path long enough to risk the 260-character limit): `Folders.warnings` is filled by the engine instead of always empty, shown where the app already shows it (Settings, diagnostics). (2) The first-run footer line "Welcome to PenDevo · data in …" exists only in the preview fixture: show it in the real app on the first start, or remove it from the fixture so pictures match the app (pick what the spec and design updates say). (3) The "high log rate" chip in the Logs tab (spec: a source writing more than about 2,000 lines a second; viewing only, nothing throttled). (4) The port 80 hint when the port is held by PID 4 (http.sys) as the docs describe. (5) Stale texts: Create user "Read-only and custom privileges come after the MVP."; the Databases empty state "Add a MySQL or Redis instance" (six engines); the Add instance note `data\<name>` (real: `data\databases\<name>`); "Settings › Network" (the tab is "Ports and network") in download.rs and command_pipe/components.rs; the CLI help "Settings > Defaults" (no such tab); the CLI help lists the error kinds `unreachable` and `program_not_found`; "1 folders need attention". (6) design-updates G.7 ("PHP < 7.4, Node < 16") updated to what the code does (missing VC runtime, x86, past end of life). (7) Missing previews for the guide: New project per template (WordPress, Next.js, Nuxt, Vite, Existing folder), the Logs hint box, the Share bar on the project page, Delete user, Root password, 2.7f, the Mailpit card, the tray menu (Windows notifications only if a preview is possible). Then the guide pages that say a fixed item is missing are brought in line, and the pictures touched are taken again | Built (c13fae3, 4991c70, b495a60, cc0c5c2): items 1 to 6 built; item 7 adds the previews 1.4wp, 1.4nx, 1.4nu, 1.4vi, 1.4ex, 2.1n, 2.1du, 2.6r (now registered) and tray; the Logs hint box (1.3d), the share bar (1.3n), 2.7f and the Mailpit card (3.1) already had previews (not real); Windows notifications cannot be previewed (drawn by Windows) |
| 23.8 | **Troubleshooting and the check.** A page of common problems (a port in use, a project that does not start, the browser warns about the certificate, a component that needs attention, where the logs are). Then the check: every how-to in the guide is followed once in the release build on a fresh data folder, and each step that does not match the app is fixed in the guide; every link and image in `docs/guide/` resolves; every line of the 23.0 feature list points at a section that really explains it. A milestone summary | Built (a42e8eb, 7b0db05, 19cafa8, 556a47d): troubleshooting page, scripts/guide-check.ps1 and scripts/guide-coverage.ps1; walk-through in the app left to the owner |

Done when: the README links to the guide; every page in 23.2 to 23.8 exists with its
screenshots; every line of the feature list is covered; the screenshot script runs from a clean
checkout; the 23.8 walk-through passes.

**Summary (2026-12-09).** Built: `docs/guide/` with ten pages (index and glossary, getting
started, projects, databases, components-services-settings, command, adding-by-hand,
troubleshooting, and the feature list `features.md`), 86 pictures from preview mode taken by
`scripts/guide-screenshots.ps1`, the README as a front page, the MIT licence. 23.7a fixed the app
gaps the writing found (folder warnings, the welcome line, the high log rate chip, the busy-port
toast and HTTP.sys hint, stale texts, eleven new previews). `scripts/guide-check.ps1` passes
(links, anchors, pictures, every features.md target); `scripts/guide-coverage.ps1` lists weak
lines. The documentation steps were written by the `pendevo-docs` agent (Sonnet). Kept as the code
does: a panic writes a `panic:` line to `pendevo.log`, not a separate crash log (the spec's
`pendevo-crash.log` is not built). Left to the owner: the walk-through in the app (first start and
installs, a new project opened in the browser, HTTPS and the DNS rule, the busy-port toast,
database backup/restore/import, Terminal PATH and the `pendevo` command, update and restart,
share, folder warnings, Copy diagnostics), then a push.

### Milestone 24: Settings in tabs
- Asked by the owner on 2026-12-03: turn the Settings sections into tabs instead of one long
  page of cards: General, New project defaults, Web proxy and domains, PHP defaults, Port
  ranges, Network and logs, Sharing (the exact tabs and their order to be agreed).
- It also fixes the New project defaults card, where folder names are cut ("php-8.3.14-…")
  in three narrow columns since builds are chosen by folder (design updates T): a tab has room
  for one field per row or wider fields.
- Also left from milestone 21 to check by hand: Remove from system PATH (UAC), a new terminal
  from the Start menu after a change, Put PenDevo first.

Done when: Settings shows four tabs in a row under its title; each card's fields sit in their
tab; New project defaults shows full folder names; a tab with unsaved edits shows a dot; Save
and Reset work across tabs; New project (1.4) shows the runtime and web server fields one per
row, with full folder names; the previews match their renders.

Decisions (owner, 2026-12-03):
1. **Four tabs**, in this order (first asked as seven, merged on 2026-12-03):
   - **General**: data and projects folders, theme, restart projects, when the window is
     closed, terminal, editor, max log size and the log and diagnostics links.
   - **New projects**: the default builds (PHP, web server, Node.js, Apache, Nginx, Bun) and
     the PHP defaults, under their own small headings.
   - **Web and domains**: the Web proxy port and Nginx, the domain suffix and its DNS rule,
     local HTTPS, Sharing (Cloudflare).
   - **Ports and network**: the port ranges and the HTTP proxy for downloads.
2. **Horizontal tabs** in a row under the Settings title, the open tab underlined.
3. One Save and one Reset for all tabs, as today.
4. A tab with unsaved edits shows a small dot after its name.

How it is built (Rust decisions, explained by their effect):
- Inside a tab each group keeps a small heading, and fields get one per row or wide columns,
  so folder names are no longer cut.
- A field typed wrong in another tab keeps Save disabled as today; the message names the tab,
  and that tab's dot turns red.
- The open tab is remembered while PenDevo runs; Settings opens on General after a restart.
- Dialogs opened from Settings (Change the domain suffix, Orphans, Install cloudflared) work as
  today from their tab.

| Step | What | Status |
|---|---|---|
| 24.1 | Design: 4.1 redrawn with the tab row, one screen per tab (4.1 General, 4.1b New projects, 4.1c Web and domains, 4.1d Ports and network); the variants https, dns, suffix and sharing move to Web and domains, orphans to General; the dot and the red dot; `design/INDEX.md`; section V in `docs/design-updates.md` | ✅ Done: the second General group is "Editor and logs" with the links; Save and Reset are greyed out with nothing changed, as in the app |
| 24.2 | UI: the tab row and the four tabs in `pages/settings.rs`, the dots, the tab named in the error; previews, fixtures and snapshots for each tab and the moved variants | ✅ Done: six unit tests for the dots and the message; the unused `card_row` widget removed; the tall windows for sharing, dns and https dropped |
| 24.3 | Design and UI: in New project (1.4) the runtime and web server fields are no longer split into columns: one field per row, full width, so build folder names (such as the web server Version, today cut to "httpd-2.4.…") show in full. Redraw 1.4 and its variants that show these fields, then the UI, previews and snapshots | ✅ Done: 1.4 and 1.4b redrawn; the body still scrolls in a 640-point window |
| 24.4 | Checks and docs: previews compared with the renders, the spec's Settings section, this roadmap and the summary | ✅ Done: spec updated; nine preview and render pairs match |

**Summary (2026-12-03).** Built: Settings in four tabs (General, New projects, Web and
domains, Ports and network) under the title, with one Save and Reset, a blue dot on a tab with
unsaved edits, a red dot on a tab with a wrong field and the error naming that tab. New project
defaults and the New project dialog (1.4) show one build per row with full folder names.
Messages that named old Settings cards now name the tabs; Theme left the design (the app has
only the light theme). Tests: 514 pass; six unit tests for the dots and the message; snapshots
4.1 to 4.1d, 1.4, 1.4b, 1.3, 1.3h, 1.8b and the moved variants. Small differences left between
designs and the app: a greyed Save is grey in the app and pale blue in the design; the
Connected line is green in the app. Left to check by hand: the hand checks from milestone 21.

### Milestone 25: Installing components
Asked by the owner on 2026-12-03. Plan agreed on 2026-12-03. Done when: dialog 3.3 opens with
no version picked and no Install button until one is picked; its progress box has a Cancel
that stops the install; 1.1h opens with nothing ticked and no Install button; a PenDevo with
no Nginx build asks to install the Web proxy at start and closes when the user says no; a
Cancel at any step of an install (download, checksum, unzip, the run check) leaves no folder
in `bin`.

What the code does today (checked on 2026-12-03):
- Dialog 3.3 picks the newest release that is not installed by itself. Install is always
  shown (greyed out when nothing can be installed). The footer Cancel only closes the dialog;
  the download goes on and is stopped from the Components page.
- 1.1h ticks Nginx, PHP, Node.js and MySQL; Nginx is ticked and locked as required.
- Cancel stops the download and the unzip (checked before each zip entry), and the `.tmp-`
  folder is deleted. It is not checked while the SHA-256 is computed or while the program is
  run as a check, so a Cancel pressed after the unzip still ends with an installed build.

Decisions (owner, 2026-12-03):
1. **Dialog 3.3**: no release is picked when it opens. The Install button, the notes and the
   "Goes to bin\…" line show only once a release is picked.
2. **Cancel in 3.3**: while the picked release installs, its progress box has a **Cancel**
   link that stops the whole install. The footer button becomes **Close**: it only closes the
   dialog, and the install goes on (with its progress on the Components page).
3. **The Web proxy is asked for at start**: when PenDevo opens with no Nginx build, a dialog
   asks to install the Web proxy (Nginx, the newest in the catalog). Yes downloads it, with
   progress and Cancel in the dialog (Cancel goes back to the question; a failure shows the
   error with Retry). No shows a warning that PenDevo cannot work without the Web proxy and
   closes the app. Nginx leaves 1.1h.
4. **1.1h**: PHP, Node.js and MySQL, nothing ticked; the Install button shows only once
   something is ticked ("Install N components").
5. **Cancel at every step**: the SHA-256 check stops on Cancel, and Cancel is checked once more
   right before the finished folder is moved into `bin`, so a late Cancel leaves nothing.

How it is built (Rust decisions, explained by their effect):
- The question is a dialog over the Projects page that cannot be closed any other way than
  its buttons. It shows whenever no Nginx build is installed, so a data folder without one
  (a new data folder chosen in Settings, an Nginx folder deleted by hand) asks again.
- No closes PenDevo the same way as Quit in the tray (nothing runs yet at that point).
- 1.1h shows while there are no projects and nothing but Nginx and the CA bundle is
  installed (today: nothing installed), since Nginx now comes first.
- The catalog is built into the app, so the Nginx release is known even offline; the download
  itself needs the internet, and a failed download says so with Retry.

| Step | What | Status |
|---|---|---|
| 25.1 | Core: Cancel during the SHA-256 check and right before the move into `bin`. Unit tests: a cancel at each step leaves no folder | ✅ Done: `verify::sha256_file_unless_cancelled`; SHA-1 (old releases) is checked for Cancel once it is done |
| 25.2 | Design: 3.3 (nothing picked; the progress box with Cancel, Close), 1.1h (no Nginx, nothing ticked, no button), the new 0.1 Install the Web proxy (question, downloading, the warning on No); `design/INDEX.md`; section U in `docs/design-updates.md` | ✅ Done: 0.1, 0.1b, 0.1c, 3.3c new; 1.1h, 3.3, 3.3b changed |
| 25.3 | UI: dialog 3.3 | ✅ Done: preview and snapshot 3.3c added |
| 25.4 | UI: 1.1h and when it shows | ✅ Done |
| 25.5 | UI: dialog 0.1 at start, closing the app on No | ✅ Done: `dialogs/install_proxy.rs`, `dialogs::fixed_frame` (no ✕, no Escape); shows while the Snapshot has no proxy version; Close PenDevo cancels a running Nginx install and quits like the tray's Quit; previews and snapshots 0.1, 0.1b, 0.1c |
| 25.6 | Real tests: Cancel during the unzip of a real MySQL zip leaves nothing in `bin`; previews compared with the renders; the first start checked by hand on a new data folder | ✅ Done: `a_cancel_during_a_real_mysql_install_leaves_nothing` (MySQL 8.4) passes; the unzip took 3.1 s to stop inside a large file, so each zip entry is now copied in pieces and stops in under 0.1 s. Previews 0.1, 0.1b, 0.1c, 1.1h, 3.3, 3.3b, 3.3c match their renders. The first start on a new data folder is left to the owner |
| 25.7 | Docs: the spec (first run), this roadmap and the summary | ✅ Done |

**Summary (2026-12-03).** Built: Install the Web proxy (0.1, 0.1b, 0.1c), asked whenever no
Nginx build is installed, with no ✕ and no Escape; Quit PenDevo warns and closes the app.
Install component (3.3) opens with nothing picked and shows Install only once a release is
picked; its footer button is Close, and the progress box has a Cancel that stops the install
(3.3c). Install the basics (1.1h) offers PHP, Node.js and MySQL with nothing ticked and no
Install button until something is ticked. Cancel now stops every step: the SHA-256 check, the
unzip (also inside a large file) and a Cancel pressed during the run check. Tests: unit tests
for a cancel at each step and for when 1.1h shows; snapshots 0.1, 0.1b, 0.1c, 1.1h, 3.3, 3.3b
and 3.3c; the real test on a MySQL 8.4 zip (the unzip stops 0.08 s after Cancel). Left to
check by hand: the first start on a new data folder (0.1, then 1.1h), and the hand checks left
from milestone 21.

### Milestone 26: Faster builds and a faster app start
Asked by the owner on 2026-12-03, after weighing a rewrite in Go for build speed (declined).

Measured on 2026-12-03 (dev profile, `rust-lld` and `opt-level = 2` for dependencies already
on): an edit in the app and a build: 3.5 s; an edit in core and a build: 9 s; building the tests
after an edit: 28 s; running all tests: 13 to 21 s. The core has 18 test files, each linked as
its own exe.

Decisions (owner, 2026-12-03):
1. The core's test files become modules of one test binary (`tests/all/`); a real test is run
   by name filter instead of `--test real_x`. Docs and the coder agent's notes follow.
2. Dev builds drop the debug info of dependencies (`debug = false` for `"*"`); our own
   crates keep full debug info. Release builds do not change. If still slow, line tables only
   is the next choice (owner to agree).
3. `cargo-nextest` is left for later (tests that share ports or folders could clash).
4. Then: find what slows the app start, measure it, and plan fixes with the owner. The owner
   runs PenDevo from a hard disk (HDD), where a cold start is sometimes slow: count the files
   read and folders walked before the first frame, and measure cold starts, not only warm ones.
5. The start fixes (owner, 2026-12-03): first log the time of each part of the start, and open
   the window before the engine loads, with a Loading state until the first Snapshot (buttons
   that send commands are disabled meanwhile). A lighter bin scan (a cache by folder change
   time; Rescan still reads everything) and moving the HTTPS, PATH and tool lookups after the
   first frame are decided after the owner's cold-start measurement.

What the logs showed (2026-12-02 and 03): "engine loaded in" 60 to 90 ms warm, 1 to 2 s on
the first start after a while, once 14.3 s (bin scan 7.7 s). `Core::load` runs on the main
thread before the window is created.

| Step | What | Status |
|---|---|---|
| 26.1 | One test binary for the core's tests; debug info off for dependencies; the times measured before and after | ✅ Done: tests built after a core edit 31.9 s → 5.0 s; an app edit and a build 9.3 s → 2.7 s; a core edit and a build 5.8 s → 4.7 s; running the tests unchanged (13.8 s). One real test file: `cargo test -p pendevo-core --test all real_services:: -- --ignored --nocapture`; real tests from several files at once need `--test-threads=1` |
| 26.2 | The app start: the time of each part of the start written to the log (settings, projects, the bin scan and what follows it, HTTPS, leftovers, tools lookup, first snapshot, the window and its first frame) | ✅ Done: two INFO lines per start, "start: …; engine N ms" and "window: …; first frame N ms after start" |
| 26.3 | Design: the Loading state shown while the engine loads (the sidebar is drawn, pages show what is loading now, such as "Scanning components in bin (5 of 14)…", with a thin progress bar by stage; buttons that send commands are disabled); section W in `docs/design-updates.md` | ✅ Done: screens 1.1j and 1.1k |
| 26.4 | The window opens first: the engine loads on its own thread, the UI draws the Loading state until the first Snapshot. Owner (2026-12-03): the sidebar is locked (greyed, not clickable) until the first Snapshot, so only the Projects Loading screen exists; the status line and bar show after 0.3 s; closing the window or Quit during loading closes at once and starts nothing | ✅ Done: `projects/loading.rs`; the tray menu shows Open, a greyed Loading… and Quit while loading; a load that panics shows its error; the line's space is kept during the first 0.3 s |
| 26.4b | Fix: Close while a database starts. Owner (2026-12-03): one status per instance, the same words everywhere (Initializing, Starting, Running, Stopping, Stopped, Crashed); Close waits on the Stopping services view until a starting service is up, then stops it cleanly, with a Close now link (clean stop at once); a new launch waits for a closing PenDevo, then opens; a half-made data folder is never used | ✅ Done: one status in the Snapshot for each instance; Close waits on Stopping services, Close now stops cleanly at once (kill only after 20 s, 30 s for PostgreSQL); a new launch waits up to 10 s for a closing PenDevo; data folder creation is never cut and a half-made folder is made again; real MySQL 8.4: 7.6 s from Quit to stopped, clean. Later the same day (owner): Close now removed (a clean stop cannot be sooner than the start, and data folder creation is never cut; it took 54 s on the owner's HDD); the waiting lines say what they wait for; the log records Initializing and how long the data folder took; instances are labelled "name (build folder)" in the closing view and the tray |
| 26.4c | Fix: a download stuck before its first byte could not be cancelled | ✅ Done: each download's network part runs on a helper thread and the install checks Cancel every 100 ms; 30 s with no bytes fails with Retry; name lookup 15 s, connect and TLS 20 s, the answer 60 s; the HTTP proxy from Settings is now used (empty means direct, as its hint says), for every download |
| 26.4d | Every Cancel of a background task turns at once into a greyed Cancelling… until the task ends; every task kind stops at every stage | ✅ Done: Install, CreateProject, Backup, Import, RefreshCatalog, Xdebug, PECL; fixed: release lookup, catalog refresh, Xdebug lookup and late Cancel, PECL leftovers, a project saved after a late Cancel. Later: a cancelled New project deletes its folder only when this create made it (owner); the Adminer download has its own line (design 2.1x); every spinner is `pen::spinner` |
| 26.4e | Cancel audit (owner, 2026-12-03): after the New project Cancel bug, read-only reviewers go through every cancellable task line by line (each stage, each blocking call, each child process, the UI wiring, the cleanup); the findings are fixed by one coder agent, one group at a time, with a test each; reviewers run again on the fixed code until a pass finds nothing. Owner (2026-12-03): a cancelled create in an existing folder that was completely empty when the create started removes what PenDevo wrote, so the folder is empty again; a folder with files is never touched. Closing PenDevo while tasks run: the Stopping services view lists them too, cancels them, waits for their clean-up (not for them to finish) and then closes, with a time limit so it never hangs | First pass: 5 reviewers, about 30 findings, all real, fixed in 1293084 (databases: an Import Cancel could still drop the tables), beb4b9e (installs), 17a9261 (closing cancels tasks and waits for their clean-up; 2-minute limit, then Close anyway), 3ab55c0 (Xdebug, PECL), 1540a6d (new project, stuck dialogs), d6eb303 (Cloudflare Connect as a task). Second pass: about 25 findings, smaller, all real, fixed in b0bcd96 (closing and UI: nothing starts while closing, Quit over open dialogs, an untrusted CA not served), 31da8b2 (databases: no Cancel during a drop, a drop refused while the database is in use or busy) and 7777911 (installs, new project, Xdebug). Third pass: 11 findings, fewer and narrower (a Backup and an Import's backup could share one file; New project could follow an old create again through ended_creates; closing during HTTPS setup), all real, fixed in 415f78d. Fourth pass (on the newest fixes): 7 findings, mostly gaps left by the third-pass fixes (Import dialog stuck after an unseen task, Install the basics box after Cancel, PostgreSQL Delete user during a backup), all real, fixed in 9e199d8. Fifth pass (only 9e199d8): 2 small findings, fixed in ae92e0d with the Import dialog offering Import again after a finished import. The flaky fakesvc tests were made deterministic (ports outside the OS's free range; a test clock), 30 runs in a row. Audit closed on 2026-12-03 (findings per pass: about 30, 25, 11, 7, 2); full suite 668 passed. Real tests not run again |
| 26.4f | Fix: New project followed the old cancelled task after a second Create | ✅ Done (14faf5e): the dialog follows only a task newer than the click; every task kind logs its cancel; no extra "Stopped -> Starting" after a data folder is made; real Cancel tests for Joomla and WordPress (download 0 to 7 ms, unzip 33 to 323 ms) |
| 26.6 | A smaller exe, so Windows opens PenDevo sooner (owner, 2026-12-03: shorten the time until the window shows; the Loading screen stays as it is). Measure what fills the 21 MB exe, drop unused library features, compare opt-level, codegen and linker settings; report size, "before main" and the app's speed before and after | ✅ Done (a43eb18): 21.4 MB → 13.1 MB; eframe without wgpu (the app draws with OpenGL/glow only since 81531b4), fewer regex Unicode tables, fat LTO, opt-level "s" with opt-level 3 kept for hashing, compression, TLS and egui; frame time and first frame unchanged; 24 → 22 imported DLLs. Release builds take longer (fat LTO); dev builds are unchanged |
| 26.7 | Remove the "Project web servers and apps" table from Services (3.1). Owner (2026-12-03): the page keeps only the Web proxy and Mailpit cards, with empty space below (no hint line). The RAM sampling (only the table used it, every 2 s) and the never-filled child process list go too; the PIDs stay (diagnostics), and the process list used for crashes, reattach and leftovers stays. Designs 3.1 and 3.4, the spec and the PNGs follow. After 26.6 | ✅ Done (1c51636): table, RAM sampling and child process list removed; PIDs kept; designs 3.1 and 3.4, spec (also glow only, exe about 13 MB) and design-updates Y updated |
| 26.8 | Fixes for files deleted by mistake (owner, 2026-12-03: "fix"). (1) A build folder whose pendevo.json is gone keeps its old id from builds.json (same kind and folder name, id not held by another folder). (2) Projects and instances store the pinned build's version and folder name next to the id; a missing build shows "PHP 8.4.15 missing" with Install (as design-updates D.4), which installs the same version from the catalog and repins. (3) The instance Config dialog (2.8) can change the instance's build, only within the same version line (e.g. MySQL 8.4.x); Start checks that the build exists and says so plainly. (4) catalog.cache.json saves only what the check found from the official sources, not the merged list | ✅ Done (fc4b88c, c8a86f0, aa4f815, 5f019d9): new screens 1.1l and 1.3i, Build row in 2.8; design-updates Z Owner (2026-12-03): the same-line rule also holds for an instance that was never started; to change the line, remove the instance and add it again |
| 26.9 | The Web proxy starts as soon as the Nginx install from Install the Web proxy (0.1) finishes (owner, 2026-12-03: installing it there is reason enough, no other condition). Today it starts only at the next PenDevo start. After 26.8 | ✅ Done (7cf6641): the 0.1 dialog sends InstallProxy; the proxy starts when that install is Done, not on Cancel, failure or closing; Components installs never start it |
| 26.10 | Closing PenDevo waits for a running Cloudflare Disconnect (deleting the tunnel can take minutes) like it waits for HTTPS setup, within the same 2-minute limit, and shows it in the closing view; a Disconnect cut by Close anyway leaves the account so the next start still shows Connected and Disconnect can be pressed again. Added after closing 26 (promised during the Cancel audit) | ✅ Done (8e02888): closing and Quit PenDevo? show "Disconnecting Cloudflare: deleting the tunnel…"; Connect and Disconnect refuse to start while closing |
| 26.5 | The owner measures a cold start (after a reboot) from the HDD; then decide on a lighter bin scan and moving HTTPS, PATH and tool lookups after the first frame | ✅ Measured 2026-12-03 right after a reboot: before main 5371 ms (Windows loading the 21 MB exe, its DLLs and the antivirus check), window 525 ms after main, engine 2702 ms (projects 732, bin scan 961, components 463, settings 155, databases 137). Again on 2026-12-03 with the 13.1 MB exe, first start of a freshly built exe after a reboot: before main 4081 ms, window 239 ms after main, engine 3785 ms |

Summary (closed 2026-12-03): builds after an edit take about 3 s (app) and 5 s (tests after a core
edit); every Cancel and the closing path were audited in five passes; the start log measures the
time before main; the exe shrank from 21.4 MB to 13.1 MB, so a cold start from the HDD shows the
window after about 4.3 s instead of 5.9 s (the owner finds this good enough); the Services process
table and RAM sampling are gone; deleted manifests, registries and builds are handled (26.8); the
Web proxy starts right after its first install (26.9). Left: most of the remaining wait before
main is likely the antivirus scan of a new exe; signing release builds may help (not planned).


## Milestone 28: Older component versions
Asked by the owner on 2026-12-03 ("Node.js from 10 up if possible"). This replaces the earlier
decision (design-updates K.6) that older builds are only copied in by hand: older builds are
offered where the official source publishes a hash for them; the others stay "install by hand +
Rescan". Research on 2026-12-03: Node.js (dist/index.json + SHASUMS256.txt per version),
Composer (.sha256sum), Bun (SHASUMS256.txt), MariaDB (REST API with SHA-256) have official
hashes for old builds; PHP archives, Nginx, MySQL, PostgreSQL, Apache and older GitHub assets
of Redis, Mailpit, Adminer and cloudflared do not.

| Step | What | Status |
|---|---|---|
| 28.1 | Node fixes that hold today: npm 6 (Node 10-14) writes no node_modules/.package-lock.json, so npm install runs at every start; Node 10 prints a dns.promises warning in project logs; corepack is missing before 14.19/16.9 and gone from Node 25, but the first-run text and Terminal PATH name it; templates (Next.js, Vite...) need a minimum Node and must hide or refuse older builds | ✅ Done (f365cc7): own install marker for npm 6; dns.promises patched from Node 11.14; corepack named only when the build has it; Next.js 20.9+, Nuxt 22+, Vite and Laravel 20.19+/22.12+; real test with Node 10.24.1 and 14.21.3 |
| 28.2 | Node.js older versions: one entry per major from 10 up (the newest patch of each), from index.json, hash from that version's SHASUMS256.txt over HTTPS (fetched at install time if needed); the "Show older versions" switch comes back in Install component; end-of-life majors carry an "end of life" label. Every Check for new versions finds the newest patch of each major (owner, 2026-12-03) | ✅ Done (850c5ae): majors 10+ (newest patch each), SHASUMS256 fetched in parallel at the check, EOL dates from nodejs/Release in refresh.rs, "Show older versions" back, new screen 3.3d; design-updates AB |
| 28.3 | The owner checks 28.2, then the same for Composer, Bun and MariaDB | ✅ Done (be0e292): Composer (lines from getcomposer.org/download, hashes from .sha256sum), Bun 1.1+ (one releases call), MariaDB 10.6+ from its REST API, now refreshed by Check for new versions; design-updates AD |
| 28.3a | Owner (2026-12-03): (1) a project with no npm dependencies no longer runs npm install at every start; (2) the right column of Node rows in Install component shows the LTS codename for every LTS major (Hydrogen, Dubnium...) and nothing for non-LTS majors, instead of "archives"; (3) New project hides archived Node builds that are not installed (installed ones stay) | ✅ Done (59cc131): install skipped when package.json has no dependencies or workspaces; LTS codenames for every LTS major; archived releases hidden in New project unless installed |
| 28.3b | Owner (2026-12-03): drop the "Show older versions" switch (lists are short): every release shows, supported ones first, end-of-life groups below with their label, search finds all; MariaDB keeps the supported series and, of the end-of-life ones, only LTS series; Composer keeps only the newest 2.x and the newest 1.x (owner, 2026-12-03) | ✅ Done (408cabb): switch removed; MariaDB end-of-life series kept only for LTS (table in refresh.rs: 10.6, 10.11, 11.4, 11.8, 12.3; add new LTS series there); Composer 2.11.3 and 1.10.28 |
| 28.4 | Refresh the built-in assets/catalog.json to the newest releases of every component, with official hashes or PenDevo-computed ones where the source has none (as today) | ✅ Done (b58bd06): built-in list written from the real refresh (ignored test write_the_refreshed_releases_for_the_built_in_catalog); Node 26.14.0/24.23.0, Mailpit 1.34.1, cloudflared 2026.12.0, CA bundle 2026-12-03; no newer Nginx, Apache, MySQL, PostgreSQL builds in existing lines |
| 28.5 | PostgreSQL 19 added to the built-in catalog (owner, 2026-12-04) with a real test (create, start, query, stop an instance); PostgreSQL 14 (end of life since November 2026) moves to the end-of-life group | ✅ Done (01a7874): 19.0 build 2 with EDB's official .sha256; postgresql.conf names pg_hosts.conf for 19+; 14 end of life; real test postgresql_19_runs passed. Follow-up: switch the other PostgreSQL entries to EDB's official hashes and take 18.7 build 2 |

Summary (closed 2026-12-04): Install component lists older Node.js majors (10 up), Bun lines,
Composer 2.x and 1.x, and MariaDB series (maintained ones plus end-of-life LTS), all with
official hashes; no "Show older versions" switch: supported releases first, end-of-life groups
below. MariaDB joined Check for new versions. Node fixes: npm 6 install marker, no dns warning on
Node 10-11, corepack named only when present, template minimums, no install without
dependencies. The built-in catalog was refreshed from the real refresh (an ignored test writes
it). PostgreSQL 19 added (pg_hosts.conf for 19+), 14 end of life, all PostgreSQL entries on
EDB's official hashes (build 2, 8b77d00). Left: PHP archives, Nginx, MySQL, Apache and older
GitHub assets still install by hand + Rescan (no published hashes).

## Milestone 30: Databases linked to projects
Asked by the owner on 2026-12-03. The MVP spec listed "linking databases and services to
projects" as out of scope; this milestone brings part of it in.

Decisions (owner, 2026-12-03):
- New project and the project page get a multi-select dropdown "Start with" listing the
  database instances grouped by engine (MySQL, MariaDB, PostgreSQL, Redis; written so that new
  engines such as MongoDB only need a new kind). Joomla, WordPress and Laravel suggest the first
  MySQL or MariaDB instance.
- Starting a project starts its linked instances first (those already running are skipped) and
  waits until they run before the project's On start commands; an instance that fails to start
  fails the project start with a message naming it. Start when PenDevo opens on the project
  starts its linked instances too, with no tick on the instance.
- Stopping a project never stops its instances (A1): several projects may share one.
- Removing an instance that projects link to asks first, names those projects, and unlinks it.
- No connection details are written into project files (.env, wp-config.php); the project page
  only shows them to copy.

| Step | What | Status |
|---|---|---|
| 30.1 | Design: 1.4 with "Start with" (closed and open), the project page field, the Remove instance question; owner approves | ✅ Done (01df6cb), approved 2026-12-04. Owner decisions: "Remove instance…" (red) at the bottom of the instance Config dialog; removing an instance always deletes its data folder (owner change, 2026-12-04; backups are kept, no typing of the name); a project whose linked instance fails to start shows Crashed; Redis gets a Connection details block (host, port, password if set). New project gets shorter: the Database and Mail cards become one short note line (1.4, 1.4c-e redrawn) |
| 30.2 | Core: links saved per project (by instance name, kept when an instance is renamed if renaming exists), start order and waiting, Start when PenDevo opens, unlink on remove; tests | ✅ Done (389ab5f): start_with per project, SetProjectStartWith, waiting with a 10-minute backstop, Crashed with "x did not start: reason", RemoveInstance keeps the data folder unless delete_data, linked projects and connection details in the snapshot; engine/links.rs |
| 30.3 | UI: the multi-select widget, New project, project page, connection details to copy; New project grows with the window like Install component (owner, 2026-12-04: option C; it scrolls with a fixed footer in a small window); previews and snapshots | ✅ Done (1ccdfc0): widgets/multi_select.rs, dialogs/remove_instance.rs; RemoveInstance always deletes the data folder, backups kept; Escape closes an open dropdown first |

Summary (closed 2026-12-04): projects have a "Start with" list of database instances (New
project and the Runtime tab, a multi-select grouped by engine); starting a project starts and
waits for them, a failure leaves it Crashed with the reason; stopping never stops them. The
Runtime tab shows connection details to copy (SQL and Redis). Instances can be removed from their
Config dialog: the data folder goes, backups stay, links are removed. New project grows with the
window. A real test (real_links, c6054c9) covers the start order, stop and removal. Left: MongoDB
is not a PenDevo component yet; connection details are never written into project files.

## Milestone 29: PHP projects with Node.js
Scope agreed on 2026-12-03 (table above). Decisions (owner, 2026-12-04):
- The terminal icon on a running row sits left of the Share icon, the same icon button.
- Composer 1.x is dropped from the catalog: Packagist.org shut down Composer 1 metadata on
  2025-09-01, so `require`, `update` and `create-project` no longer work with it. Install
  component offers only the newest Composer 2.x; a 1.x build already in `bin\composer` stays
  usable (Rescan) and can still be picked in Terminal PATH. Creating a Laravel project needs
  Composer 2.
- Blank PHP is really blank (owner, 2026-12-04): it no longer writes an `index.php`. Like Blank
  with Node.js or Bun, it needs a missing or empty folder and offers "Open a terminal in the
  folder after creating", so a tool such as `composer create-project` can fill the folder.
- Design 29.2 approved (owner, 2026-12-04), with: "Remove public/hot" as a link like other
  warnings; the actions column 232 points wide; Node.js version after Backend port. The
  terminal icon shows on every running row, PHP, Node.js and Bun alike, and on rows running in
  a terminal; Not set up rows keep their "Open terminal" button.
- Planned without asking (owner may object): the `public/hot` warning shows only when the
  address in that file does not answer (a Vite started in a terminal gives no warning); Laravel
  projects that already exist keep their "vite" On start command; Existing folder with
  `package.json` suggests the default Node.js of Settings › Defaults.
- No Laravel version choice (option A): `composer create-project laravel/laravel` with no
  version, so Composer installs the newest Laravel the picked PHP runs. Checked on 2026-12-04
  with Composer 2.11.3: PHP 7.4 got Laravel 8.6, PHP 8.0 got 9.5, PHP 8.2 got 12.12, PHP 8.3 got
  13.11 ("Cannot use laravel/laravel's latest version v13.11.0 as it requires php ^8.3").
  Laravel 8 builds with Laravel Mix and has no `build` script, so the create runs
  `npm run build` only when package.json has a `build` script, else `npm run production` when
  it has one, else no build.
- Old PHP is left as it is (owner, 2026-12-04): Composer 2.11 blocks every laravel/framework
  10.x (security advisories), so a Laravel create on PHP 8.1 or older fails at
  `composer create-project`; PenDevo does not filter PHP versions for Laravel (a table would
  need updating with every Laravel release) and does not turn the advisory block off. The template note says so. An older Laravel on a newer PHP is made in a terminal
  and added with Existing folder.

| Step | What | Status |
|---|---|---|
| 29.1 | Catalog: drop Composer 1.x (refresh and built-in catalog), docs (design updates AD.2) | ✅ Done (e7a8c61) |
| 29.2 | Design: 1.4 with "Node.js version" (None first) for every PHP template and the Laravel note; Blank PHP's note and terminal checkbox; the terminal icon left of Share on a running row; the `public/hot` warning with Remove; owner approves | ✅ Done (d04f9f2), approved 2026-12-04 |
| 29.2b | Fix: a Blank Node.js project (Not set up) opens its row by itself every time PenDevo opens, although section 669 of design updates keeps such rows closed | ✅ Done (50683c9): the engine often finished before the first frame on a warm start, so the UI missed the loading snapshot; the real app now treats the first snapshot it reads as the opening |
| 29.3 | Core: PHP projects keep an optional Node.js; Laravel needs Composer 2 and a Node.js; Laravel create runs npm install and npm run build once and no longer adds a "vite" process; Existing folder with package.json suggests the default Node.js; Blank PHP writes no index.php and needs an empty folder; the stale `public/hot` check and its Remove command; tests | ✅ Done (fc71fa2): ProjectWarning::StaleViteHot and Command::RemoveViteHot (runtime/vite_hot.rs, engine/vite_hot.rs: checked every 2 s, address re-tried every 10 s, 500 ms timeout; a public/hot with no readable address counts as stale); Laravel needs Composer 2 before any download; php_folder_wants_node |
| 29.4 | UI: New project, the terminal icon, the `public/hot` warning; previews and snapshots | ✅ Done (ab400e4): previews 1.1n, 1.4f, 1.4g; Node and Bun running rows get the terminal icon too, so older 1.1 designs differ there |
| 29.5 | Real test: a Laravel project is created with public/build, starts with no Vite process and serves its page with CSS over `https://` (local HTTPS); then `npm run dev` in its terminal environment: the HTTPS page loads the Vite client and CSS from the dev server with no mixed-content or CORS error and a change to resources/css/app.css reaches the open page by hot reload; the same with a custom suffix (`.test`); stopping Vite gives the stale `public/hot` warning and Remove brings back the built CSS; PHP 8.1 gets the newest Laravel it runs; docs and the milestone summary (owner, 2026-12-04: test HTTPS and hot reload) | ✅ Done (20c9051, a40dfd7, 6824a4c): real_laravel.rs; Laravel 13.45 on PHP 8.6 and Node 24 in 203 s; hot reload on .localhost and .test over HTTPS in about 2.1 s, no mixed-content or CORS error; stale warning 6 s after Vite stops; PHP 8.1 fails cleanly at Composer (security advisories) |

Summary (closed 2026-12-04): every PHP template can take a Node.js (None by default; Laravel
needs one), and npm install runs on start when package.json has dependencies. Laravel is
created with Composer 2 only, builds its assets once (npm run build, or npm run production for
Laravel Mix) and runs no Vite; hot reload is the owner's npm run dev in the project's terminal,
opened from a new terminal icon on every running row (PHP, Node.js, Bun). A public/hot left by
a stopped Vite gives a warning, a footer notice and a Remove link. Blank PHP writes nothing and
can open a terminal after creating. Composer 1.x left the catalog. Rows of projects that do not
start with PenDevo stay closed at open on a warm start too (29.2b). Real test real_laravel
covers HTTPS, hot reload on .localhost and .test, the stale warning and PHP 8.1. Left: Laravel
on PHP 8.1 or older fails at Composer's advisory block (owner: leave it); a retried create
appends to the same create.log; the M23 guide should show old Laravel and old JS framework
versions made in a Blank terminal.

## Milestone 31: Git as a component
Asked by the owner on 2026-12-04. Done when: Git installs from Components, a new terminal opened
after choosing it in Terminal PATH runs `git --version` with that build, and a project's
terminal has it on PATH.

Checked on 2026-12-04: Git for Windows publishes each release on GitHub
(git-for-windows/git) with a SHA-256 per asset (the asset digest and the release notes). Only the
newest release is maintained. The full build comes as `Git-<v>-64-bit.tar.bz2` (about 120 MB,
208 MB for 2.56.1.windows.2), MinGit as a zip, PortableGit as a 7z self-extractor. The owner's
PATH today has Laragon's PortableGit 2.18.0 (`D:\laragon\bin\git`).

Decisions (owner, 2026-12-04):
1. **The full Git for Windows build** (Git Bash, `less`, `ssh`, Git Credential Manager), not
   MinGit, from the `.tar.bz2` asset.
2. **The built-in catalog has only the newest release; Check for new versions fetches the newest
   release of each of the three newest lines** (for example 2.56, 2.55, 2.54); the two older
   lines are marked end of life and listed below (section AD).

Technical choices (Claude, to confirm while building): Git gets its own Components tab and a
Terminal PATH slot (`git`, and `bash` only if it does not clash with other slots: decide and
say); the project terminal environment adds the newest installed Git (Git is not
pinned per project). Unneeded parts of the archive (HTML docs, debug files) are left out. PenDevo
never writes the user's `~/.gitconfig` or credentials.

| Step | What | Status |
|---|---|---|
| 31.1 | Catalog, install, Components tab, Terminal PATH slot, project terminal; unit tests, a real install and a real Terminal PATH check; docs | ✅ Done (e603c23): bzip2 0.6.1 (pure Rust) and tar 0.4.46; 207.5 MB download, 382 MB installed without the unused LLVM/rustc DLLs (the HTML docs stay so `git help` works, owner 2026-12-04); only <git>\cmd on PATH, Git Bash stays off PATH (Claude); previews 3.2g and 5.1g |

## Milestone 32: A denser Databases list and small fixes
Asked by the owner on 2026-12-04, after milestone 18. Done when: about 10 instances fit the
Databases list without scrolling at the usual window size, an engine is one click away, and
the fixes below are in.

Decisions (owner, 2026-12-04):
1. **One line per instance** (about 30 px): status dot (green running, grey stopped, red
   crashed), name, port at the right in grey; the full address and the database or index count
   in the tooltip and on the instance page.
2. **Group headers that fold**: "MYSQL · 3" with "2 running" at the right; a click folds or
   opens the group, and PenDevo remembers which groups are folded.
3. **An engine filter** at the top of the list (All 10, MySQL 3, Redis 2, …), only engines that
   have instances, shown from about 6 instances up.
4. **A clear message for a broken dump**: PenDevo checks a `.dump` file before a Meilisearch
   restore and says it is not a Meilisearch dump, instead of Meilisearch's "file is being used
   by another process".
5. **The Start with list scrolls**: in New project its open list gets a height limit, so at
   the smallest window it no longer covers the dialog title (preview 1.4ds).
6. **Mailpit build choice**: the Mailpit card in Services gets a Build list, "Newest installed"
   by default (today PenDevo always runs the newest installed Mailpit).

Redis and Meilisearch stay in Databases, and the page keeps its name (owner, 2026-12-04).

| Step | What | Status |
|---|---|---|
| 32.1 | Design: the denser list with folding groups and the engine filter (2.1 and its variants), the Mailpit Build list (3.1), the Start with height limit (1.4ds); owner approves | Done (ed1616f): 2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s, 2.1sb, new 2.1g and 2.1gf, 3.1, new 3.1b, 3.4, new 1.4ds; design updates AP; approved by the owner on 2026-12-04, with the database or index count added to the instance page header line |
| 32.2 | Build the Databases list (rows, folding groups remembered, filter) with previews compared | ✅ Done (3d5044d): one 28 px line per instance with its tooltip, folding group headers with running and crashed counts, folded groups saved in the settings, the engine filter from 6 instances (wrapping, not saved), the database or index count in the instance page header; previews 2.1, 2.1g, 2.1gf and the variants compared with the renders |
| 32.3 | Dump file check before a Meilisearch restore, the Start with height limit, the Mailpit build choice; tests and previews | ✅ Done (2ca6e95): a file that is not a gzipped tar archive with `metadata.json` is refused before anything stops or changes, with the AP wording; the Start with list keeps to 280 px and scrolls (1.4ds); Services › Mailpit › Build with Newest installed by default, saved in the settings, used at the next start or Restart, falling back to the newest build when the picked one is gone; real tests updated and passing; previews 1.4d, 1.4ds, 3.1, 3.1b compared with the renders |
| 32.4 | Design (owner, 2026-12-04: group headers and their instances read as one list): group headers on a light band in the table-header colour of the right-hand cards, a little bolder; instance rows indented about 12 px; about 10 px between groups; rows 26 px and a tighter filter area so 10 instances in 6 groups still fit at 1100×640 (2.1g, 2.1gf and every 2.1x showing the list); owner approves | Done (c58456e): 2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s, 2.1sb, 2.1g, 2.1gf; approved by the owner on 2026-12-04, with a hovered row one step lighter than the header band |
| 32.5 | Build 32.4 with previews compared | ✅ Done (df01d68): group headers on a `subtle` band with `ink2` text, instance lines 26 px and 12 px in, 10 px between groups, filter chips 2 px apart between lines with 6 px below and the title 10 px above them; a hovered line in `sidebar`, one step lighter than the band (AP.8); the list column drawn white as in the design, so that hover shows; previews 2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s, 2.1sb, 2.1g, 2.1gf compared with the renders |

### Milestone 32 summary

Closed 2026-12-05. The Databases list shows each instance on one 26 px line (status dot, name,
port, a tooltip with the address and state), indented 12 px under folding group headers per
engine on a light band, with the count, how many run and how many crashed; groups are 10 px
apart, a hovered line is one step lighter than the band, and the list column is white as in
the design; folded groups are kept in the settings. From six
instances an engine filter of wrapping chips narrows the list (not saved). The instance page
header gives the database count (the index count for Meilisearch) while it runs. Restore on
Meilisearch first checks that the file is a dump (a gzipped tar archive with
`metadata.json`) and refuses others before anything stops, which replaces the os error 32
message of milestone 18 for that case. The Start with list in New project keeps to 280 px and
scrolls, so it no longer covers the dialog title. Services › Mailpit has a Build list: Newest
installed by default, a picked build is saved and used at the next start or Restart, and a
picked build that was removed falls back to the newest one (the setting stays as it was).
Left: an archive with `metadata.json` that Meilisearch still cannot import fails as before,
with the os error 32 text; the 1.4d design (five groups, about 294 px) predates the limit, so
that list now scrolls a little.

## Milestone 27: Self-update
Plan agreed with the owner on 2026-12-05 (on top of the 2026-12-03 decisions in the table row).

Decisions:
1. **SHA-256 only, releases built by GitHub Actions (owner, 2026-12-05, final)**, replacing the
   minisign signing planned earlier that day: there is no signature and no key. Releases are built
   only by the release workflow on GitHub Actions (the owner does not build or upload release files
   from their PC, for fear of a GitHub account ban); a pushed tag `v<version>` makes a draft
   release, which the owner publishes by hand. Each release carries `pendevo-manifest.json`
   (version, zip name, size, SHA-256); PenDevo installs a downloaded zip only when its size and
   SHA-256 match the manifest of the same release. The risk this leaves is in milestone 34, item 3.
2. Checks GitHub Releases of `pencodio/pendevo` once a day by itself, plus a Check for updates
   button; pre-releases are skipped. A newer release shows "Update and restart" and "Skip this
   version" (2026-12-03).
3. Replace in place: the running exes are renamed to `.old`, the new files are put in place,
   PenDevo restarts, and the `.old` files are deleted once the new version has started. No
   separate update.exe.
4. Around the update (owner, 2026-12-05): an update stops every running project, database and
   service, and after the restart starts again exactly what was running before; the update dialog
   lists what will be stopped before it starts. When the new version does not start, the next
   launch rolls back to the `.old` files by itself and says why; the `.old` files are deleted only
   after the new version has started once.

| Step | What | Status |
|---|---|---|
| 27.1 | Release packaging and the download check: `scripts/make-release.ps1` (release build `--locked`, `check-release.ps1`, the zip, `pendevo-manifest.json` with version, file name, size and SHA-256, the `.sha256.txt`, the release notes), run by `.github/workflows/release.yml` on a tag `v*` (the tag must match the Cargo version) to make a draft release the owner publishes. In core: read the manifest and check a downloaded zip's size and SHA-256 against it, with tests | ✅ Done: `scripts/make-release.ps1` (one script for CI and a local try, `-Tag`, `-SkipBuild`, `-OutDir`), the release workflow (draft release; manual runs give an artifact, optional tests), `update::manifest` in core (`parse_manifest`, `verify_download`), `docs/releasing.md`. The minisign signing first made for this step was removed on 2026-12-05 (decision 1) |
| 27.2 | Update check (daily and on demand) against GitHub Releases, version compare, skip-this-version; design screens for the owner's approval | ✅ Done (check): `update::check` in core (Releases API and manifest, semver, drafts and pre-releases skipped, offline and rate limits told apart, `<data>\update-check.json`), the daily check (a minute after start, then once a day; only the app's engine, `engine::start_with_update_checks`) and Check for updates, the Updates group in Settings › General with the daily switch, Update available in the sidebar, Skip this version (design updates AW). Approved by the owner on 2026-12-05 (with a failed daily check retried after 1 hour): screens 1.1p, 4.1f to 4.1i and 4.2 to 4.2e (the update dialog, its progress and errors, the rollback notice; drawn from Snapshot fields 27.3 fills; Update and restart opens the release page until then) |
| 27.3 | Download, verify, replace in place, restart; CLI `pendevo version` shows a newer release, `pendevo update --yes` | ✅ Done: `update::install` (download over HTTPS to `<data>\update`, size and SHA-256 against the manifest, the two programs taken out; the folder must be writable) and `update::restart` (`.new` copies, rename to `.old`, `pending.json`, the old process starts and watches the new one for 120 s and goes back by itself with `rolled-back.json`; a later start of a new version that never loaded goes back too; exit code 75 for a hand-over), Update and restart in the app (stop everything, swap, close, restart; what ran is started again), the failed automatic check retried after an hour, `pendevo update --check` / `--yes` (exit 2 without `--yes`), `pendevo version` names a newer release, `help ai`; `release-test` feature for the ignored real test `real_update::` (fake GitHub on 127.0.0.1, a 9.9.9 build, a rollback and an update), and `check-release.ps1` refuses such a build (design updates AW 12 to 16) |
| 27.4 | Real test of a full update from a local test release (zip and manifest); milestone summary | ✅ Done: `real_update::` passed twice in a row (rollback 3.9 s and 2.9 s, update 3.1 s and 4.0 s, a Redis instance stopped and started again around each), `real_cli::` 6 of 6 passed; owner (2026-12-05): "PenDevo cannot replace its files" keeps the 4.2d layout (design updates AW.14) |

### Milestone 27 summary

Closed 2026-12-05. A tag `v<version>` pushed to GitHub makes the release workflow build PenDevo
with `scripts/make-release.ps1` and leave a draft release with the zip, `pendevo-manifest.json`
(version, file name, size, SHA-256) and the `.sha256.txt`; the owner publishes it by hand. There
is no signature: a download is installed only when its size and SHA-256 match the manifest of the
same release. PenDevo checks GitHub Releases a minute after it starts and then once a day
(switch in Settings › General › Updates, a failed check is tried again an hour later), and on
Check for updates; drafts and pre-releases are skipped. A newer release shows in Settings and in
the sidebar, with Update and restart and Skip this version. Update and restart downloads and
checks the zip, stops everything, renames the running programs to `.old`, puts the new ones in
place and restarts; the new version starts again what ran and deletes the `.old` files. When it
does not start within 120 s, or a later start finds it never loaded, PenDevo goes back to the
old files by itself and says why (4.2e). A folder PenDevo cannot write gives "PenDevo cannot
replace its files" in the 4.2d layout. `pendevo version` names a newer release and `pendevo
update --check` / `--yes` do the same from a terminal. The real test `real_update::` runs a
rollback and an update against a local fake of GitHub with a 9.9.9 test build.
Left: the first real release on GitHub by the owner (push the tag, check the draft, publish it);
a real update between two published versions once there are two. Screens 1.1p, 4.1f to 4.1i
and 4.2 to 4.2e were approved by the owner on 2026-12-05.

## Milestone 33: MCP server (dropped)
Dropped by the owner on 2026-12-05: the CLI of milestone 22 covers what an MCP server would give AI coding tools (they all run shell commands), with `pendevo help ai`, `--json`, exit codes, `--yes` and `pendevo help --json` (step 22.14). Reopen only if real users need to drive PenDevo from an AI app with no terminal. The scope below is kept for that case.

Asked by the owner on 2026-12-04, to come right after milestone 22 (CLI). Scope only: the plan
(decisions, steps, design screens) is agreed with the owner before work starts.
- An MCP server in the CLI of milestone 22 (such as `pendevo mcp`, over stdio), so AI coding
  tools (Claude Code, Cursor, VS Code and others) can use PenDevo: list projects and instances
  with their status, ports and URLs; start, stop and restart them; create a database and give
  its connection details or `.env` lines; read the last lines of a project's or an instance's log.
- Built on the CLI of milestone 22: the same commands and the same way of talking to a running
  app, so the MCP tools add no new behaviour of their own.
- Open: which actions are offered (read only by default, or start and stop too; never remove or
  drop without a separate opt-in); a Settings switch to turn it on, with the lines to paste into
  each tool's MCP config (a Copy button); whether passwords and keys are ever returned; how the
  tools behave when the app is not running.

## Milestone 35: Maintainability review
Asked by the owner on 2026-12-05; comes after milestone 27 and before 34 (security review), so the
security review reads the tidied code. Scope only: the plan (steps, order of files) is agreed with
the owner before work starts.
- Not about the release profile (`opt-level = "s"`, fat LTO, from step 26.6): that changes only
  the machine code in the exe, not the source.
- Split files that grew too long into parts by purpose. Longest on 2026-12-05 (about 161,000
  lines in 258 files): `core/src/engine/databases.rs` 4,190, `core/src/platform/windows.rs`
  4,026, `app/src/dev/fixtures.rs` 3,963, `cli/src/output.rs` 2,902,
  `core/src/command_pipe/projects.rs` 2,852, `core/src/catalog/refresh.rs` 2,739,
  `cli/src/args.rs` 2,671, `core/src/api.rs` 2,319, `app/src/ui/pages/settings.rs` 2,318,
  `app/src/ui/dialogs/new_project.rs` 2,118.
- Find repeated code and keep one copy; long functions split into named steps; names and
  docblocks consistent with the code style rules (clear over short, every function documented).
- No change in behaviour: fmt, clippy and the full suite (and the snapshots) pass before and after
  each step; one area per commit so a step is easy to review and to revert.

Plan agreed with the owner on 2026-12-05:
- No hard file-size limit: a file is split only when it holds several jobs; files over about
  1,500 lines are put on the list to look at.
- The real test files (`real_*.rs`) come last, and only their repeated parts are merged.

| Step | What | Status |
|---|---|---|
| 35.1 | Survey, no code change: long files, functions over 100 lines, repeated code; a short report (`docs/maintainability-review.md`) with a proposed split for each file, for the owner | |
| 35.2 | Core: `engine/databases.rs`, `api.rs`, `command_pipe/projects.rs` | ✅ Done, no behaviour change: `api/` (7 files, `crate::api::*` unchanged), `engine/databases/` (users, backups, drop, import, test fixtures), `command_pipe/projects/` (versions, plan, plan_create, create, config); `plan_create` in named steps in its own commit, `plan_services` in named steps; one copy of `now_ms` (`clock.rs`), `to_hex`, the name checks, `program_environment`, `refused`/`failed`/`newest_notice`, `runtime_word`, `WebServerKind::component` and `JsEngine::component` (also used by the app), the database runtime helpers (`runtime/database_helpers.rs`); docblocks for the core helpers the review listed. Full suite passes after each commit; real tests: `real_mongodb::` 9/9, `real_meilisearch::` 7/7, `real_cli::` 6/6 (2 passed on a second run alone), `real_postgres::` 6/7 and `real_services::` 9/12 with the same failures on the 35.1 commit (Node 10/24 missing from the test data, Node 18 cannot resolve `.localhost`, ports still in TIME_WAIT, PostgreSQL 16 test build older than the catalog) |
| 35.3 | Windows and sources: `platform/windows.rs`, `catalog/refresh.rs` | ✅ Done, no behaviour change: `platform/windows/` (spawn, processes, files, network, registry, desktop, cert_store, pipes, tray_icon; `platform::windows::*` unchanged), `catalog/refresh/` (php, node, composer, bun, mariadb, mongodb, github; `catalog::refresh::*` unchanged); `AttributeList::with_job_and_handles`, `registry::read_value`, `nrpt::run_elevated_cmd` (DNS rule and system PATH), `write_entry` for zip and tar in `catalog/install.rs`; the forbidden API test now looks for DPAPI decryption in `platform/windows/files.rs`. Full suite passes after each commit; real tests: `real_exec::` 1/1, `real_tray::` 1/1, `real_terminal_path::` 2/2, `real_git::` 2/2, `real_cli::` 6/6, `real_services::` 9/12 with the known failures (Node 10 missing, Node 18 cannot resolve `.localhost`, ports still held); `real_cert_store::` and `real_dns_rule::` not run (they need Windows prompts answered by hand) |
| 35.4 | CLI: `output.rs`, `args.rs`, `lib.rs` | ✅ Done, no behaviour change: `help/` (mod, projects, exec, db, components, app; `command_help` asks each area, text byte for byte the same: `help`, `help <command>`, `help ai`, `--json` and the usage errors compared before and after each commit), `args/` (db, components, project, exec, share, update, test_support), `lib.rs` split into `launch`, `logs`, `run_db`, `run_components`, `run_projects`, `update` with `execute` only dispatching; each db command read in its own function and the db requests built apart from `run_db`; one shared option reader (`split_option`, `option_value`, `timeout_seconds`); the CLI uses core's `size_text`; docblock for `main`. Full suite passes after each commit; real tests: `real_cli::` 6/6 (on a second run; the first run failed and its output was cut, see the step report), `real_update::` 1/1 |
| 35.5 | UI: `settings.rs`, `new_project.rs`, `dev/fixtures.rs` | ✅ Done, no behaviour change: `pages/settings/` (form, layout, general, new_projects, web, network), `dialogs/new_project/` (form, fields, runtime, notes) with the thin wrappers dropped for `templates::choices`, `dev/fixtures/` (builders, projects, project_page, databases, components, settings, services, app_wide, ui_state) with the long fixture functions in named parts; `databases/backups.rs` and `connection.rs` shared by the page and Search (the Meilisearch card keeps its own row and connection box, a shared one would change its look); one `running_backup`/`running_import`, `pen::paint_spinner_ring`, `list_header`, `dialogs::running_items`, `db_form::create_buttons`, `core::clock::civil_date` for both date formulas; docblocks for the four app files. The project page Domain field was moved to `choices::full_domain` and reverted at the owner's request (2026-12-06): typing `shop.localhost` with suffix `test` still saves `shop.localhost.test`, a subdomain. Full suite passes after each commit: app 233, core 738 (3 ignored), snapshots unchanged |
| 35.6 | Full suite and real tests; repeated parts of the real tests; summary. Also: real_cert_store and real_dns_rule with the owner clicking the admin prompts (agreed 2026-12-06); the known real-test environment failures (missing Node 10, Node 18 and `.localhost`, ports held after a run, old PostgreSQL 16 test build); the first-run real_cli failure; the timing flake in fakesvc `stop_during_start_stops_and_never_runs` | ✅ Done; real_cert_store 1/1 and real_dns_rule 1/1 run with the owner on 2026-12-06 (two Security Warning prompts; the DNS rule was already set up, so no UAC prompt): shared helpers in `tests/all/common.rs` and `cli_support.rs`; the fakesvc test deterministic (30 runs); the first real_cli failure was a code bug, fixed in 8668f68: `pendevo start` could take the Web proxy's own project list page for the project's answer before a reload served the new route, so that page now carries `X-PenDevo-Fallback` and the HTTP check ignores it; Node builds checked by id (Node 10 found, `fetch` checked from Node 18), PostgreSQL 16's version line accepted, a `TestEngine` that stops the engine on drop (ports no longer held). Real tests: all pass (real_cli 6/6 twice, real_services 12/12, real_postgres 7/7, real_templates 6/6, real_update 1/1, real_soak 2/2 in a 5-minute run) except one real_share quick-tunnel run hit Cloudflare's 429 limit (passed on another run). Full suite: core 739, app 233 with snapshots, core integration 52, fakesvc 19, cli 42 + 16, 13; 0 failed. Found: a Windows SessionEnding while the engine still loads may leave the Web proxy starting after the stop (worked around in the test; fix planned as 35.7) |
| 35.7 | Engine: a SessionEnding (Windows sign-out or shut-down) that arrives while the engine is still loading stops everything, the Web proxy included, and nothing starts after it; a test for it | ✅ Done in 725f1f6: a SessionEnding queued during the load is carried out before anything that starts when PenDevo opens (projects, instances, Web proxy, Mailpit, DNS), which are then skipped, and every start after it is refused; unit test `a_session_end_during_the_load_starts_nothing` (fails before the fix); the real_share workaround removed. Full suite 0 failed (core 740, app 233, integration 52); real_tray 1/1, real_services re-attach 1/1, real_share Cloudflare connect 1/1 |

**Summary (2026-12-06).** Milestone 35 is closed. The ten longest files are split by purpose
(`api/`, `engine/databases/`, `command_pipe/projects/`, `platform/windows/`, `catalog/refresh/`,
the CLI `help/`, `args/` and `lib.rs` parts, `pages/settings/`, `dialogs/new_project/`,
`dev/fixtures/`, the databases backups and connection cards); repeated code is kept once in core,
the app and the real tests; every function the review listed has a docblock. No behaviour change
except three bug fixes found on the way: `pendevo start` no longer takes the Web proxy's fallback
page for the project's answer (35.6), and a Windows session end during the engine load starts
nothing (35.7); the project page Domain field keeps its own rule (owner). Full suite at the end:
core 740 (3 ignored), app 233 with snapshots, core integration 52, fakesvc 13 + 19, cli 42 + 16;
0 failed. Real tests: all pass, including real_cert_store and real_dns_rule with the owner; one
real_share quick-tunnel run can hit Cloudflare's 429 limit. Left: nothing in this milestone; next
are 36, then 34 (security review), then 23 (user guide).

## Milestone 37: Project check
Asked by the owner on 2026-12-06; comes after milestone 36 and before 34 (security review). Scope
agreed in chat; the steps are planned before work starts.

PenDevo only **reports** that a project needs a look and **where**; it never changes the folder
or the project by itself and has no fix buttons (owner). A hint may name a command
("Run pendevo composer install"). No backup of code (that is Git's job).

Where: a one-line "This project needs a look" band on the project page whose Details button
opens a dialog listing each problem with what was found; a small warning mark on the project's row; `problems` in `pendevo describe --json`;
`pendevo start` prints them when the project does not come up. Checked on Start, when the watched
files change and when the project page opens; no constant scanning.

Checks for every project: the folder is gone or empty; the folder now looks like another kind
than the one it was created as ("Created as Laravel, but the folder now looks like WordPress
(wp-includes/, wp-config.php)"), read with the same folder reading as `pendevo create`.

PHP projects (Laravel, WordPress, Joomla, plain PHP): the web root or its index file is missing;
the project's PHP does not fit `composer.json` (`require.php`, `config.platform.php`); a config
file is missing (`.env`, `wp-config.php`, `configuration.php`) or points at a database,
user or port PenDevo does not have; `vendor/` missing while `composer.json` is there.

Node.js projects (Next.js, Nuxt, Vite) and Bun: `package.json` is gone; the framework does not
match ("Created as Next.js, but package.json has nuxt, not next"); the script of the start command
is gone; the project's Node.js does not fit `engines.node` or `.nvmrc`; another package manager's
lockfile than the project's; `node_modules/` missing (a note only: packages are installed on
start); when a start times out, the log shows the app listening on another port than the one
PenDevo gave it through PORT ("The app listens on 5173; PenDevo gave it 41234 through PORT").

Rules fixed when the steps were planned (2026-12-07):
- A problem never blocks Start, Stop or any other action; what failed before still fails the
  same way. A project with problems does not open its row by itself.
- Each problem has a stable code (`folder_missing`, `looks_like_other`, `php_version`, …), a
  severity (**problem** or **note**; `node_modules/` missing is a note), one line saying what is
  wrong, one line of what was found (file names, versions) and an optional hint that names a
  command. The same list feeds the page, the row, `describe` and `start`.
- "Created as" is the project's template; `Blank` and `Existing` projects are only checked
  against their runtime (a PHP folder that turned into a Node one, or the other way round).
- A config file is only compared with PenDevo when it points at this computer (`127.0.0.1`,
  `localhost`, `::1`): the port must be one of PenDevo's instances of that engine; the database
  and the user are checked only while that instance runs (PenDevo knows its lists then), else
  only the port is.
- The wrong port of a process from a PenDevo terminal keeps its row warning (1.1g); the timeout
  port line is for starts PenDevo made and shows in the box, not as a second row warning.

| Step | What | Status |
|---|---|---|
| 37.1 | Core: the checks. A `project_check` module in `crates/core` with one function that reads a project's folder (no network, no process) and returns its problems, using the folder reading of `pendevo create` (`templates::detect`) plus a "looks like" reading for Laravel (`artisan`, `public/index.php`), WordPress (`wp-includes/`, `wp-config.php` or `wp-load.php`), Joomla (`configuration.php` or `libraries/src/`, `administrator/`), Next.js, Nuxt and Vite (their `package.json` dependency). Every check of the milestone text except the timeout port; PHP fit reads `require.php` and `config.platform.php` (Composer constraint syntax, the same matcher the template ranges use where possible); Node fit reads `engines.node` and `.nvmrc` (`lts/*` and names are skipped); the config files read `.env` `DB_*`, `wp-config.php` `DB_HOST`/`DB_NAME`/`DB_USER`, Joomla `configuration.php` `$host`/`$db`/`$user`, compared with a small list of PenDevo instances and their databases and users passed in. Tests: one fixture folder per problem and per clean template | Done: `project_check::check_project(&Project, &CheckInputs) -> Vec<Problem>` (problems before notes); `Problem` has `code`, `severity` (problem or note), `text`, `found` and an optional `hint`, and serialises with snake_case codes; `CheckInputs` holds the resolved PHP and Node.js versions (a pin is resolved by the caller) and `InstanceFacts` (name, engine, port, databases and users only while the instance runs). 17 codes: folder_missing, folder_empty, looks_like_other, web_root_missing, index_missing, php_version, config_missing, config_port, config_database, config_user, vendor_missing, package_json_missing, framework_mismatch, script_missing, node_version, other_lockfile, node_modules_missing. Decisions: a Blank Node.js project's empty folder is not a problem; a WordPress without `wp-config.php` is a note (its installer has not run), a Joomla without `configuration.php` is skipped while `installation/` is there; `package.json` missing in a Blank or Existing folder project is told only when a start command runs a script; a folder that turned into the other runtime skips that runtime's checks; the project's package manager is Bun for Bun, else `packageManager`, else the one PenDevo's install picks (pnpm, yarn, npm). Tests: 30 unit tests, one fixture folder per problem and per clean template |
| 37.2 | Core: when it runs and where it lands. `ProjectView.problems` (sorted, problems before notes); checked on Start (before the start sequence, never blocking), when a watched file changes (the folder watch adds `.env`, `wp-config.php`, `configuration.php`, `.nvmrc`, `artisan` and the folder itself going away), when the project page opens (a `CheckProject` command) and on window focus as the folder re-read does today. A start that times out with no HTTP answer reads the last lines of the app's log for a listening port ("localhost:5173", "port 5173", "http://127.0.0.1:5173") and adds the timeout port problem when it differs from `PORT`. Tests: engine tests with a fake folder (a file removed, the folder renamed away, the page-open command), the log port reader on real Vite, Next.js, Nuxt, Express and Astro start lines | Done: `ProjectView.problems` holds the last check plus the timeout port problem (new code `start_port`, cleared by the next start or stop; hint "Pass the port: <suggested command>" for a known framework, else "Make the app listen on process.env.PORT"). Checked when PenDevo opens, on Start, on a watched file or the folder's own removal (`.env`, `wp-config.php`, `configuration.php`, `.nvmrc`, `artisan` added), on `Command::CheckProject` (sent once when the project page opens), on window focus (the app now sends `WindowFocused` when the window gets focus back; it was never sent before), after the project's settings change and after an instance's database list is read. Databases come from the running instance's list once read; users are not compared (`InstanceLists.users` is `None`: PenDevo does not read users from the server). The log reader reads only this start's part of the app log, after a start whose dev server did not open `PORT` or that gave no HTTP answer. Tests: 8 log reader tests, 4 engine tests (a file removed, the folder renamed away and deleted, Start, the page-open command, the timeout port) |
| 37.3 | Design: "This project needs a look" on the project page as one amber line under the header bands, above the tabs ("This project needs a look · <first problem> (+N more)", cut with "…", a small Details button, no close button), and a modal "<project> needs a look" with the whole list (each problem with its line, what was found in mono and the hint; notes in grey under a divider; the list scrolls past a height limit; footer "PenDevo checks again when these files change." and Close; no fix buttons); the warning mark on the row (a small amber mark after the name, tooltip "Needs a look: <first problem> (+N more)", clicking it opens the project page with the dialog open). Screens 1.3o, 1.3p, 1.3pb and 1.1t, design updates BA; owner approves | Done (approved by the owner 2026-12-07; the ✕ is kept next to Close): screens 1.1t (the mark and its tooltip on crm-laravel), 1.3o (the one-line band on crm-laravel, four problems), 1.3p (the dialog with four problems, the list past its 260 pt limit and scrolling; the user problem was dropped at approval because PenDevo does not check users) and 1.3pb (the dialog with one problem and one note on shop-next), design updates BA (also: a project with only notes gets the same line in grey, "Good to know · <first note>" with Details, and no row mark; `start_port` alone gives no mark). Reworked after the owner's review: the tall box (old 1.3o, 1.3ob) became the line and the dialog |
| 37.4 | UI: the one-line band, the dialog and the row mark as approved in 37.3; previews and snapshots for 1.3o, 1.3p, 1.3pb and 1.1t, plus a project with only notes (the grey band) | Done: the band (`ui/pages/project/needs_a_look.rs`) under the other header bands on every tab, amber with the first problem and "(+N more)", grey "Good to know" for notes only, Details opens the dialog; the dialog `Dialog::ProjectProblems` (`ui/dialogs/needs_a_look.rs`) on a new shared `limited_frame` (body at most 260 pt with 16 pt padding, scrolls; ✕, Close and Esc close it; it closes by itself when the list empties); the row mark after the name with its tooltip (not for `start_port` alone), a click opens the page on its first tab with the dialog. Previews and snapshots 1.1t, 1.3o, 1.3p, 1.3pb and `1.3-good-to-know`; tests: the mark opens the page with the dialog, Details opens it and Close closes it. No existing snapshot changed |
| 37.5 | CLI: `problems` in `pendevo describe --json` (code, severity, text, found, hint) and a "Needs a look" part in its text output; `pendevo start` prints the problems when the project does not come up (and in `--json`); `pendevo help --json` and the AI rules name the field. Tests: CLI output snapshots and the JSON shape | Done: `ProjectDetails.problems` and `TargetOutcome.problems` (protocol type `ProjectProblem`: code, severity `problem` or `note`, text, found, hint or null; always present, empty when none). describe checks the project again before it answers (new `Command::CheckProjectNow` replies with the version of the snapshot that holds the check, so a change to an unwatched file such as `composer.json` shows); a start or restart of a project that did not come up carries its problems, checked again the same way; a stop or a success carries none. Text: a "Needs a look" part after the overview of describe and after the log lines of a failed start, notes under "Good to know", what was found indented under each line and the hint after "→". The describe and start help (and so `pendevo help --json`) and the AI rules name the field. Tests: CLI text and JSON shape of describe, notes only, a failed start with its problems; pipe engine tests (describe gives index_missing, then php_version once `composer.json` changes; a failed start gives index_missing) |
| 37.6 | The notes-only dialog title (owner decision 2026-12-07): a project with only notes gets the dialog title "<project> · Good to know"; with any problem it stays "<project> needs a look" | Done: the title in `ui/dialogs/needs_a_look.rs`, footer unchanged; design updates BA.4 and BA.6; preview and snapshot `1.3-good-to-know-dialog` (landing-nuxt, one note) |
| 37.7 | URL rewriting on Nginx for any PHP folder (owner, 2026-12-07). Today Nginx sends unknown URLs to `index.php` only for the Joomla, WordPress and Laravel templates; a Blank or Existing project (for example a repo cloned from GitHub) gets `try_files $uri $uri/ =404;`, so pretty URLs give 404. There are only two behaviours (every PHP framework and CMS uses the front controller), so no per-framework list. Change: a project setting **URL rewriting** with **Auto** (the default), **Send to index.php** and **Files only**. Auto picks Send to index.php when the folder looks like Laravel, WordPress, Joomla, Drupal, Symfony or CodeIgniter (the 37.1 "looks like" reading, extended), or when `.htaccess` (web root) has a `RewriteRule` to `index.php`; else Files only. Auto follows the folder: the watched files (`.htaccess`, `composer.json`, `artisan`, …) make PenDevo write the project's Nginx config again and reload it while it runs. UI: in the project's Proxy tab, shown for Nginx only ("URL rewriting: Auto (Laravel detected)" with the two fixed choices); for Apache a grey line "Apache reads .htaccess". CLI: `pendevo describe` shows the mode in effect and why; `pendevo project set` sets it. Design: the Proxy tab row and a design-updates entry; owner approves before the UI. Tests: the Auto reading per folder kind and `.htaccess`, the Nginx config per mode (snapshots), the reload on a watched file change, describe and set | Done (2026-12-07): Auto falls back to the Laravel, WordPress or Joomla template when the folder shows nothing; Proxy tab row (1.3q, 1.3qb, 1.3qc); real check with Nginx: Files only 404, Send to index.php reaches the front controller, an added .htaccess reloads Nginx with php-cgi and the Nginx master kept |
| 37.8 | Space out the Databases instance list (owner, 2026-12-07): the selected line's fill touched its group header and the lines touched each other. Instance lines 30 px high (was 26), 4 px between a group header and its first line, 2 px between lines; everything else unchanged (design updates AP.9) | Done (2026-12-07): app and every 2.1 design screen; ten instances in 2.1g now scroll at 1100 × 640 |
| 37.9 | The connection strip on the instance page (owner, 2026-12-07; design approved the same day). The connection box (URL and Copy, Adminer, HeidiSQL, Compass, the 127.0.0.1 hint, Adminer download and Install HeidiSQL states) sat under Databases, Users and Backups, so it needed a long scroll. It becomes a compact strip right under the header, outside the scroll area: `127.0.0.1:<port> · <login>` with an info mark (tooltip: the masked URL and the 127.0.0.1 hint), then Copy URL, Adminer, HeidiSQL (MongoDB: Compass; Redis: Copy password; Meilisearch: Copy URL, Copy .env, Copy key, Open dashboard); a second line only while Adminer downloads (progress, Cancel). No Copy .env on SQL and MongoDB strips (each database row has its own; owner's choice). "Start when PenDevo opens" moves to the right end of the line under the title. The scroll area keeps Databases, Users, Backups (Redis: Keys; Meilisearch: Indexes, Backups). Design screens 2.1c, 2.1cb, 2.1cm, 2.1cr, 2.1cs, 2.1ct (made 2026-12-07, uncommitted until this step) with a design-updates entry. Tests: snapshots of those screens and the existing 2.1 screens that change | Done (2026-12-07): design updates BD; the strip in `ui/pages/databases/connection.rs` (SQL, MongoDB, Redis) and `search.rs` (Meilisearch), drawn by `mod.rs` between the header and the frame; tooltips added to Adminer, HeidiSQL and Install HeidiSQL; Open in Compass is a link like Get Compass (greyed with "Start the instance first" while stopped); the Master key off tooltip has no Config link (Config is in the header); snapshots 2.1c to 2.1ct, every 2.x snapshot redrawn |

**Summary (2026-12-07).** Milestone 37 is closed. PenDevo now tells when a project no longer
matches its folder and never changes anything itself: `crates/core/src/project_check` returns
problems and notes (folder gone or empty, another kind than created, web root or index missing,
PHP or Node.js not fitting the code, config files pointing at a port or database PenDevo does not
have, `vendor/` or `package.json` missing, framework or start script gone, another package
manager's lockfile, `node_modules/` missing as a note, and the port the app really listens on
after a start that timed out). It runs when PenDevo opens, on Start, when watched files change,
when the project page opens, on window focus (which the app now really sends) and after a
database list is read. The project page shows one amber line (grey "Good to know" for notes
only) with Details opening a scrolling dialog; a row gets an amber mark that opens the page with
the dialog; `pendevo describe` and a failed `pendevo start` carry `problems`. Users are not
checked: PenDevo cannot read a server's real user list. Full suite at the end: core 841
(3 ignored), app 265 with design previews, core integration 57, catalog tool 34, fakesvc 13 + 25,
cli 46 + 16; 0 failed. The notes-only dialog title ("<project> · Good to know") was set in
37.6. Next are 34
(security review), then 23 (user guide), then 38.

## Milestone 39: Parked folders
Asked by the owner on 2026-12-07; comes after 37.7 (it uses 37.7's Auto URL rewriting) and before
34 (security review). Like Valet or Herd "park": every direct subfolder of a parked folder is a
project, so a folder made by hand or by `git clone` shows up without Existing folder.

Rules agreed with the owner (2026-12-07):
- Settings keeps a list of **Parked folders**. The projects folder (`<root>\www`) is parked by
  default; the owner can remove it.
- A new direct subfolder becomes a project named after the folder (domain `<name>.<suffix>`,
  the name made safe the way New project makes it). It is only registered: nothing starts, no
  database is made. It takes the defaults of Settings and what the folder reading finds (PHP,
  Node.js or Bun, framework, web root, URL rewriting Auto). Its row has a small **New** tag
  until the owner opens its page, starts it or changes it; projects made by New project or
  `pendevo create` are never New.
- An empty new folder (a `git clone` just begun) is not registered until it has files.
- Skipped: folders whose name starts with `.` or `_`, folders already used by a project (matched
  by path, so projects made in the projects folder are never doubled). A taken name or domain
  is numbered, not skipped (next rule).
- Found through the folder watch of each parked folder (no subfolders) and again on window focus
  and when PenDevo opens; no constant scanning.
- Same folder name in two parked folders (owner, 2026-12-07, replaces "skipped with a note" for
  taken names): the later one is registered as `<folder name>-2` (then `-3`, …), domain to
  match. A registered project never changes its name; on the first scan the projects folder
  comes first, then the parked folders in list order. The New tag's tooltip and the Settings note
  say why ("Named api-2: api is used by D:\PenDevo\www\api"). The domain can still be changed in
  the General tab; the project name itself stays fixed (it is the id of its settings, logs and
  generated config).
- A renamed folder is a new project; the old one has its folder gone.
- A deleted folder: a parked project the owner never changed (still the defaults, no linked
  database, no edited start command or settings) goes away with it; one that was changed stays,
  with the 37 "folder is gone" problem, for the owner to remove.
- Delete of a project in a parked folder (39.6): the project is its folder, so Delete stops it
  and moves the code folder to the Windows Recycle Bin, then removes the project; a folder
  restored from the Recycle Bin comes back as a project. When the Recycle Bin refuses, nothing
  is deleted, and only a second, explicit permanent delete removes the folder for good. A
  folder another project uses too is kept. Databases are never dropped.

| Step | What | Status |
|---|---|---|
| 39.1 | Core: the parked folders setting (default the projects folder), the watch and scan of their direct subfolders, registering a new project from the folder reading with the defaults, the wait while a folder is empty, the skip rules, a project's `parked` origin and whether the owner changed it since, and the removal rule for a deleted folder. Tests: engine tests with fake folders (new, empty then filled, dot/underscore, name taken, a folder of an existing project, renamed, deleted unchanged and changed), the setting saved and read | Done (2026-12-07): settings `park_projects_folder` (on by default, follows the projects folder) and `parked_folders`; a project is planned as `pendevo create` in the folder would plan it, with no download, database, extension change or start; a folder that is empty, holds only dot entries, is being cloned (fresh `.git\index.lock`) or has nothing runnable waits and is watched; hidden and system folders are skipped too; projects keep `parked` (folder, changed, opened), changed set by a save, a linked database, Start when PenDevo opens and Use this; New is cleared by CheckProject (page open); unchanged projects of a deleted folder are removed only while their parked folder is reachable; the snapshot has `parked` (folders, skipped notes) |
| 39.2 | CLI: `pendevo park <folder>`, `pendevo unpark <folder>`, `pendevo parked` (with `--json`); `describe` says a project is parked; help, `help --json` and the AI rules. Core fixes decided after 39.1 (main chat, 2026-12-07): a folder with `package.json` but no dev or start script is registered as Not set up (as Existing folder does), not skipped; a folder with only static files (`index.html`) is registered as a Blank PHP project. Tests: CLI output and JSON, the two registrations | Done (2026-12-07): `pendevo parked` lists each parked folder (projects folder mark, reachable, its projects with `new`, skipped subfolders with the reason); `pendevo park [folder]` and `pendevo unpark [folder]` (current folder without one; a relative path is read from it) change the setting as Settings does and wait for the look at the folder; park refuses a drive root, PenDevo's own folder or data folder, and a folder inside a project's folder; unpark of a folder that is not parked is not_found (exit 4); the projects of an unparked folder stay. `describe` adds `parked` {folder, found, new, changed} (null outside parked folders; a project made with create in the projects folder has found false) and a Parked line. Help, `help --json` (42 topics) and an AI rule (a clone into a parked folder needs no create; park or unpark only when asked). Core: a `package.json` without a dev or start script is registered as Not set up; static files only give a Blank PHP project (they were registered already, as Existing). Tests: engine test of both registrations, the pipe module, describe and parked text/JSON, a CLI pipe test (park by a relative path, again, unpark, not parked, a project's folder, a missing folder) |
| 39.6 | Delete in a parked folder (owner, 2026-12-07; done before 39.3 so 39.3 designs both). In a parked folder the project is the folder, so removing a project but keeping its code would leave a project that comes back on the next scan. Core: for a project inside a parked folder, Delete stops it, removes its settings, route, generated config and logs, and moves the code folder to the Windows Recycle Bin (Shell file operation with undo; no "keep code" choice); a folder restored from the Recycle Bin is picked up again by the scan. When the Recycle Bin refuses (too large or another drive without one), the core reports it and Delete can be asked again as a permanent delete. Outside parked folders Delete stays "Remove from PenDevo" (code kept). Databases are never dropped; the linked ones are named. No ignore list. CLI: `pendevo delete` follows the same rules (`--permanent` for the refused case). Tests: engine tests with a fake Recycle Bin (moved, refused, permanent), the CLI | Done (2026-12-07): the Recycle Bin is reached through the Shell's IFileOperation (undo, no UI, early failure) on its own COM thread; a progress sink stops any item the Shell would not recycle, so a would-be permanent delete is reported as refused and nothing is deleted; network and removable drives are refused before the call. Behind the `RecycleBin` trait (engine tests use a fake). Order: stop, move or delete the code folder, then remove the project, so a refused or failed move keeps the project (its view has `code_removal`, Refused with the reason) and the scan never re-registers the folder during the move. A folder another project uses is kept. The outcome names the linked instances. Command `DeleteProject {name, permanent, done}`. CLI: `pendevo delete --permanent` (refused outside parked folders); result adds `code_folder` (kept, recycle_bin, deleted), `folder`, `linked_databases`; a refusal is exit 1 kind `recycle_bin_refused` naming the permanent command. The current Delete dialog lists the code folder under Deleted for a parked project (39.4 redraws it). Help, AI rule. Tests: three engine tests (moved with restore, refused then permanent, kept and failed), three CLI pipe tests, one real ignored test (moved to the real Recycle Bin; the localhost share refused, also without the drive check) |
| 39.7 | Fix from the owner's real run of 39.5: while PenDevo ran, a project whose web root is a subfolder (Laravel `public/`) could not be moved to the Recycle Bin (0x80270021) or renamed in Explorer (Access denied). Cause: 37.7's folder watch also watched the web root, and Windows refuses to rename or move a folder while a folder inside it is open. Core: watch only the project folder; the web root's `.htaccess` is read again on window focus, page open (CheckProject), Start and a change of the project folder's watched files; Delete drops the watch of the code folder before the move and restores it when the move is refused or fails; the "in use" refusal names no culprit. Tests: engine tests (the watch set, page open reads `public/.htaccess`, the watch during and after a move), a real ignored test of a parked Laravel-like folder renamed and moved to the real Recycle Bin, 37.7's real test again | Done (2026-12-07): `folders_to_watch` holds the project folders, parked folders and waiting subfolders, never a web root, and leaves out a code folder being moved or deleted (the parked folder's waiting list included); Start reads the folder again before its check. Nothing else kept a handle inside a project folder: log watching and rotation use PenDevo's own logs folder, `public/hot` is read by its metadata, the folder reading, project check and URL rewriting open files and close them, terminals and project processes are other processes (a project is stopped before Delete). The Shell's failure reads "the folder or a file in it is open (0x…)" for sharing violations and access denied, and the Delete notice says to close what still has it open. Design updates (37.7 item 2) follow. Real test `real_web_root_lock` passes, and fails with Access denied when the web-root watch is put back; `real_url_rewriting` passes unchanged (its `.htaccess` is in the project folder, still a watched file) |
| 39.3 | Design: Settings › Parked folders (list with Add folder and Remove, a line per folder with how many projects it gives, notes for skipped names), the **New** tag on a row, and the note for a name already taken; the Delete dialog for a parked project (red **Move to Recycle Bin**, no typed name, linked databases named as kept; the permanent-delete variant with the typed name when the Recycle Bin refuses) and for a project outside parked folders (**Remove from PenDevo**, code kept, no typed name); design-updates entry; owner approves | Done (owner approved 2026-12-07 with the numbering change): screens 4.1l (Settings › General › Parked folders; the api subfolder numbered api-2 with its reason), 1.1u (New tag; api-2 with its tooltip "Found in … · New until you open or start it" and the naming line), 1.6b (Move to Recycle Bin), 1.6c (refused, Delete permanently), 1.6d (Remove from PenDevo); design updates BC |
| 39.4 | UI as approved in 39.3; previews and snapshots | Done (2026-12-07): Settings › General › Parked folders (4.1l: the projects folder row with its checkbox, other folders with Remove, counts, skipped and numbered notes, Add folder through the folder picker with the red refusal line of `pendevo park`'s rules or a folder listed already; draft edits with the tab dot, Reset and Save; the confirmation band lists them); the New tag with its tooltip (1.1u, the naming line for a numbered project); Delete project as 1.6b (Move to Recycle Bin, linked instances named as kept; the dialog stays open with a spinner while the folder moves and waits for the core's outcome), 1.6c (in place on a refusal, typed name, Delete permanently), 1.6d (Remove from PenDevo) and a shared code folder (1.6d's boxes, "Delete"), replacing 1.6; the General tab's Folder note says a parked project's folder goes to the Recycle Bin on delete. `api::park_refusal` shared by the CLI and Settings. Snapshots 1.1u, 4.1l, 1.6b, 1.6c, 1.6d (1.6 removed); 4.1, 4.1f-i, 4.2-4.2d and orphans changed by the new group (4.1f-i taller) |
| 39.5 | A real run (clone a public repo into the projects folder, see it appear, start it, delete it) with the owner, the full suite and the milestone summary | Done (2026-12-07, run by Claude on the dev instance at the owner's request): full suite 0 failed; `git clone` of laravel/laravel into the projects folder registered at once (Laravel, web root `public`, New, the check's `.env` and `vendor/` lines); Start ran `composer install` and `npm install`, came up and cleared New; a second parked folder gave `site-2` with its reason; Remove from PenDevo outside parked folders kept the code. Move to Recycle Bin first failed: the 37.7 web-root watch held `public/`, so a Laravel folder could be neither moved nor renamed while PenDevo ran; fixed in 39.7, after which delete, restore from the Recycle Bin (the project came back, New) and delete again passed. Not tried: the refused case on a USB or network drive |

**Summary (2026-12-07).** Milestone 39 is closed. Every direct
subfolder of a parked folder is a project: the projects folder is parked by default and more
folders are added in Settings › General › Parked folders (`pendevo park`, `unpark`, `parked`).
A folder made by hand or by `git clone` is registered as `pendevo create` in that folder would
make it (after a clone ends; nothing starts, no database is made), with URL rewriting Auto from
37.7. A taken name or domain is numbered (`api-2`) with the reason in the New tag's tooltip; New
clears when the owner opens, starts or changes the project. In a parked folder the project is
its folder: Delete moves the code folder to the Recycle Bin (restoring it brings the project
back), and when the Recycle Bin would delete for good nothing is deleted and the dialog asks for
a permanent delete with the typed name; outside parked folders Delete is Remove from PenDevo.
Done alongside on 2026-12-07: 37.7 URL rewriting on Nginx (Auto, Send to index.php, Files only,
with a real Nginx check), 37.8 a spaced-out Databases list, 37.9 the connection strip on the
instance page. Full suite at the end: core 864 (3 ignored), app 283 with design previews, core
integration 57, catalog tool 34, fakesvc 13 + 25, cli 47 + 19; 0 failed. The real run (39.5) found that a Laravel folder was locked by the
web-root watch; 39.7 fixed it with a real test. Next: 34 (security review, with the hidden-files
item 9), 23 (user guide) and 38.

## Milestone 34: Security review
Asked by the owner on 2026-12-05, after a first look at PenDevo's risks. Comes after milestone 22
and before 27 (self-update), and before PenDevo is given to other people. Scope only: the plan
(steps, tools, fixes) is agreed with the owner before work starts.

**The owner asks for a deeper check than the list below**: the list is only a first look by Claude.
The review must search wider, and cross-check its findings with outside help: security review
skills and rule sets from other repositories (for example Claude Code's security-review skill,
published security skills and checklists for Rust and Windows apps, OWASP guides), and tools such as
`cargo audit` / `cargo deny` for the dependencies and static analysis rules for Rust. Where two
sources disagree, the finding is checked by hand on Windows.

First look (Claude, 2026-12-05):
1. **The local HTTPS root CA can sign any domain**: no name constraints were found in the code. If
   its private key is stolen, any site (a bank, mail) can be faked on this PC. Fix to consider: name
   constraints for `.test`, `localhost` and the user's suffix; the key protected with DPAPI and
   a tight file ACL.
2. **`.reg` files written in the data folder are then imported elevated** (DNS rule, Remove from
   system PATH). Another program running as the user could swap the file between the write and
   the UAC prompt and get admin rights. Fix to consider: write it where only admins can write, or
   check its content right before the import.
3. **Self-update (milestone 27) checks SHA-256 only**: the hash comes from the same place as the
   file, so a taken-over GitHub account or release would reach every user. The owner accepted
   SHA-256 only on 2026-12-05 (releases built by GitHub Actions only, nothing uploaded from the
   owner's PC). The review should look at ways to lower this risk without uploads from the owner's
   PC, for example GitHub artifact attestations / Sigstore made by the release workflow itself
   (checked by PenDevo), immutable releases, and two-factor sign-in on the account.
4. **Folder permissions outside C:\**: a folder made at the root of another drive (`D:\PenDevo`)
   lets every account on the PC change it by default; `<data>\path` is on the user's PATH, so
   another account could plant a program there. Check and tighten the data folder's ACL when it
   is made.
5. **The CLI pipe and `describe --json`** give database passwords to any program running as the
   user (for example a hostile npm package). Consider printing secrets only with `--show-secrets`.
6. **Network listeners**: check that the Web proxy, MySQL/MariaDB, PostgreSQL, MongoDB, Redis
   (no password by default), Meilisearch, Mailpit and Adminer listen on 127.0.0.1 only, and what
   other machines on the same network can reach.
7. **Sharing over cloudflared**: check that a share exposes only that project, not Adminer, Mailpit
   or other projects through the proxy.
8. **Secrets in logs and processes**: logs and Copy diagnostics must not hold passwords; passwords
   must not be on a process's command line (other processes can read it).
9. **Hidden files served from the web root** (owner, 2026-12-07): WordPress, Joomla, Drupal and
   Blank or Existing projects serve their whole folder, so `.git/`, `.env`, `composer.json` or
   `vendor/` can be read, and through a share by anyone on the internet. Consider denying dot
   files and folders by default (except `.well-known`) on Nginx and Apache, at least on share
   routes, and what else a share should never serve.
10. **Injection**: project names, domains, aliases, paths and commands written into Nginx, Apache,
    PHP and cloudflared config files, `.env` files, `cmd.exe` lines and the hosts/DNS rule.
11. **Downloads and archives**: zip slip is handled (`enclosed_name`); also check tar.bz2 (Git),
    PECL DLLs, hashes PenDevo computed itself where the source publishes none, redirects and TLS.

Already in place: downloads only over HTTPS with SHA-256, PenDevo never runs elevated by itself, zip
extraction refuses paths outside the target.

Expected results: a written report of findings (severity, how to reproduce, fix), the fixes with
tests, signed releases ready for milestone 27, and a `SECURITY.md` (what PenDevo does and does not
do, how to report a problem).

**Plan (Claude, 2026-12-07), approved by the owner on 2026-12-07.** 6 review agents, one per area
(owner's choice). `cargo-audit` and `cargo-deny` may be installed
(`cargo install`, dev tools only, not shipped).
- 34.1 Tool check: `cargo audit` (RustSec advisories), `cargo deny` (licenses, duplicates,
  unmaintained crates), and a list of every `unsafe` block and Windows API call for 34.2.
- 34.2 Review by area, each by an independent read-only agent (no tests; not given Claude's own
  conclusions), cross-checked against outside checklists (OWASP, ANSSI secure Rust guidelines,
  Microsoft guidance on UAC, ACLs and DLL loading): (a) local rights: elevated `.reg` imports,
  data folder ACL outside C:\, PATH, DLL planting (items 2, 4); (b) network and shares: 127.0.0.1
  listeners, a share exposing only its project, hidden files (6, 7, 9); (c) injection into config
  files, `.env` and `cmd.exe` lines (10); (d) secrets in the CLI pipe, `describe --json`, logs,
  diagnostics and command lines (5, 8); (e) downloads, archives and self-update (3, 11); (f) the
  local HTTPS CA (1). Serious findings are checked by hand on Windows before they are reported.
- 34.3 Report `docs/security-review.md` (severity, how to reproduce, proposed fix); the owner picks
  what to fix and what to accept.
- 34.4 on: fixes, one step per finding or group, with tests; UI changes get a design for the
  owner first.
- Last: `SECURITY.md`, the full suite and the summary. Signing: the owner accepted SHA-256 only
  (2026-12-05), so the review only assesses options without the owner's PC (for example GitHub
  artifact attestations) and reports them.
Estimate: 34.1 to 34.3 about 1.5 to 2 hours.

**Status (2026-12-07):** 34.1 to 34.3 done; the report is `docs/security-review.md` (2 high,
10 medium, 21 low). The owner lowered H1 to low (L21, no code change, a note in `SECURITY.md`).
Other findings are still to be marked fix, later or accept.

**34.4 Import safety (H2 and M9), agreed 2026-12-07 (option A + D).** A dump from someone else must
only reach the target database.
- Every import (and its trial load) runs as a temporary login made for it:
  `pendevo_import_<random>`, random password, no superuser, rights on the target database only;
  dropped when the import ends, fails or is cancelled; leftovers (`pendevo_import_*`) are dropped
  at the next start of the instance.
- PostgreSQL: `psql` connects as the temporary role, never as `postgres`. When the database has
  its own user, the temporary role is made a member of that user and the input starts with
  `SET ROLE "<owner>"` (tables stay owned by that user, as today; `RESET ROLE` only goes back to the
  temporary role). When the owner is `postgres`, the temporary role gets CREATE on the database
  and its schemas, and after the import `REASSIGN OWNED BY <temp> TO postgres` before the drop.
  The input starts with `\restrict <random key>`; the dump's own `\restrict` / `\unrestrict`
  lines are skipped (pg_dump 17.6 / 14.19 and later write them). A psql without `\restrict`
  (older than 13.22, 14.19, 15.14, 16.10, 17.6) refuses the import with a clear message. The `psql`
  process runs in a Job Object that allows no child process (option D, a second layer).
- MySQL/MariaDB: `mysql` connects as the temporary user with ALL on the target database only
  (no FILE, no GRANT OPTION, no other database); `--local-infile=0` next to `--binary-mode`;
  `my.ini` sets `secure_file_priv` to a PenDevo folder (MariaDB's default is no limit).
- Tests: a PostgreSQL dump with `\! ...`, `\o |...` and `RESET ROLE;` + `COPY ... TO PROGRAM`
  writes no marker file and fails with a clear message; a MySQL/MariaDB dump with
  `CREATE USER`, a write into another database and `SELECT ... INTO OUTFILE` fails; normal
  imports, PenDevo's own backups (with `\restrict` lines) and table ownership still work; no
  temporary login is left after success, failure and cancel.

Done in 06521a3 for PostgreSQL (temporary role, `\restrict`, old psql refused, Job Object with
one process) and for MySQL/MariaDB only `secure_file_priv` and `--local-infile=0`. The MySQL
temporary login was not built: dumps with `DEFINER=` (views, triggers, routines, PenDevo's own
backups) cannot load as a user without SET_ANY_DEFINER, and that right leads to root. Checked by
hand on MySQL 8.4 (2026-12-07): an admin login writes any file through
`SET GLOBAL general_log_file` + `general_log`, which `secure_file_priv` does not stop, so MySQL
imports must not run as an admin either.

**34.5 Import as a user of the database, agreed 2026-12-07 (design updates BE, screens 2.7e,
2.7f).** Replaces the temporary logins of 34.4.
- Import and Restore (dialog, engine, CLI) run as a user the owner picks: a user of the instance
  whose access names the target database. Never `root`, `postgres`, `pendevo_admin` or a user
  with access to all databases (owner: not selectable, on both engines). No eligible user: the
  import is refused ("Create a user with access to <db> first").
- The client signs in as that user with its DPAPI-stored password. PostgreSQL: no temporary
  role, no `SET ROLE`; `\restrict` and the skipped `\restrict`/`\unrestrict` lines stay; old psql
  still refused. MySQL/MariaDB: `DEFINER=...` (also inside `/*!50013 ... */` and `/*!50017 ... */`
  comments) is rewritten to the chosen user; `--binary-mode`, `--local-infile=0` and the Job
  Object stay. Leftover `pendevo_import_*` logins from 34.4 are still dropped at start.
- PostgreSQL extensions that are not trusted fail with a message to create them first as
  `postgres`.
- CLI: `pendevo db import` / `db restore` get `--user <name>`; without it the only eligible user
  is used, otherwise the command fails naming the choices.
- UI: dialog 2.7/2.7b per design updates BE (2.7e Import as, 2.7f no user with + Create user
  opening 2.4 with the database ticked). Previews `2.7e` and `2.7f`.
- Also: the Adminer link follows the domain suffix (`adminer.<suffix>`, spec 2.x "Adminer follows
  the suffix"); `ADMINER_DOMAIN` (`databases/tools.rs:18`) is used for the link and the domain
  reservation; both `adminer.<suffix>` and `adminer.localhost` stay reserved and routed; the
  tooltip text in design updates BD.
- Tests: the 34.4 malicious-dump tests run through the chosen user on PostgreSQL, MySQL 8.4 and
  MariaDB, plus `CREATE USER`, a write into another database, `SET GLOBAL general_log_file` and a
  dump with `DEFINER=root@localhost` views/triggers/procedures (imports, definer is the chosen
  user); a user with access to all databases is refused; CLI `--user` cases.

34.5 done in fa6ddb0: imports sign in as the chosen user (no temporary role), `DEFINER` becomes
`CURRENT_USER`, `GTID_PURGED` and `SQL_LOG_BIN` lines are skipped, `--disable-triggers` dumps get
a clear PostgreSQL message, CLI `--user`, dialog 2.7e/2.7f, Adminer link `adminer.<suffix>`.
Real tests on PostgreSQL, MySQL 8.4 and MariaDB pass (including `SET GLOBAL general_log_file`).

**Remaining steps, agreed 2026-12-07** (owner decisions at the top of `docs/security-review.md`).
Each step with a UI change gets a design for the owner first.
- **34.6 Shares and local services (M1, M3, M5).** M1, lightest form (owner: a share is meant to
  be seen, no production hardening): share routes only answer 404 for paths with a segment that
  starts with a dot, except `.well-known`; nothing changes locally; `vendor/`, manifests, dumps
  and Apache listings stay. M3: `-H 127.0.0.1` for Next.js (npm and Bun) and the saved command of
  existing projects. M5: Adminer accepts only its own Host names and needs a per-run secret
  cookie set by the link PenDevo opens; the `login()` override only for PenDevo's instances;
  backends refuse a direct request on their port with an unknown Host (requests through the proxy
  keep working, also for names the user added to hosts). Mailpit is left as it is (Claude,
  2026-12-07, owner rule "no hardening that changes behaviour"): any guard (UI auth, a random
  webroot) breaks tests that call its API on `127.0.0.1:8025`; the remaining risk is a hostile
  page reading local dev mail. Note in the docs: phone testing over the LAN goes through a share.
  Done in edaf4bc. Differs from the text above: the proxy sends the share's public name as Host,
  so backends trust a key header (`X-PenDevo-Proxy`, key in `<data>\proxy\backend.key`, hidden
  from PHP) on PHP routes instead of a Host list alone; a direct request with neither the key nor
  a known name gets 403. Adminer tested with real sign-ins (MySQL 8.4, PostgreSQL). Design
  updates BF.
- **34.7 Meilisearch key on (M4).** Design 2.1cu and design updates BG approved by the owner
  (2026-12-07): Copy key becomes a menu (Master key, Search key) instead of a fifth button.
  New instances start with the master key on; existing ones turn
  it on at the first start after the update, with a one-time notice ("Meilisearch 1.59 now needs a
  key. Copy .env again for projects that use it."). **Copy search key** next to Copy key: the
  default search API key Meilisearch makes, for front-end code. Design first.
  Done in 8af78ea (flag `master_key_update_done` in instances.json; the search key is read from
  `GET /keys` when the menu opens, never stored). New texts: Add instance "The master key is on:
  projects and the dashboard need it; copy it from the instance page."; Config starts with "On by
  default.". The design HTML of 2.2s and 2.8s still has the old texts; this note wins. While the
  Copy key menu is open the button keeps the app's blue open-menu border, not the grey fill drawn
  in 2.1cu (owner, 2026-12-07).
- **34.8 PostgreSQL "All databases" without SUPERUSER (M11).** Such users get `CREATEDB`,
  `pg_read_all_data` and `pg_write_all_data` instead; existing ones change at the next start. A
  migration that alters a table owned by another user fails with a message naming the owner.
  Done in 30ee278. Such users get ALL on each database (as "These databases" users do), and
  switching a user to "All databases" drops its old per-table grants. The roles are checked at
  every real start. Left over: a PostgreSQL re-attached after the update keeps an old superuser
  until its next real start (to fold into 34.10 or 34.11: run the check on re-attach too); the
  Create user and Edit access dialogs show MySQL SQL text on PostgreSQL (older than this step);
  the owner wants the PostgreSQL statements shown there (2026-12-08), as a later small step.
- **34.9 Local CA (M6, L1, L4, L3).** Design 4.1m, 4.1n and design updates BH approved by the
  owner (2026-12-08). Critical name constraints (`localhost`, the suffix; both
  twins), validity 3 years with a renew warning ahead, `ca.pem` checked against the key, one-time
  re-creation of the existing CA (two Windows prompts), suffix change makes a new CA. Suffixes
  limited to reserved ones (`test`, `localhost`, `example`, `invalid`, `internal`, `local`,
  `home.arpa`); a saved suffix outside the list keeps working with a warning. Checked by hand in
  Chrome, Edge and Firefox. Design first for the warnings.
  Done in 95b9371 (differences in design updates BH item 8). Project certificates hold only the
  names the CA covers, so after a No to Renew the `.localhost` twins keep HTTPS. Left over: the
  PHP and Node trust files still read `ca.pem` when the CA files do not match; the core check that
  every domain ends in the suffix (L3) was not added; the owner's hand checks in the three
  browsers are still to do. `real_https::pages_over_https_have_no_mixed_content` failed once on
  an npm cache `EEXIST`, not on this change; it runs again with the full suite at milestone end.
- **34.10 Windows hardening (M2, M10, L5, L6).** Elevated changes through `reg.exe add` calls with
  full System32 paths, no `.reg` file; full System32 paths for `cmd.exe`, `explorer.exe`;
  `/DEPENDENTLOADFLAG:0x800` and `SetDefaultDllDirectories` for both exes; project tool commands
  with full paths or `NoDefaultCurrentDirectoryInExePath=1`; the CLI checks the pipe server's user
  and the app warns when it cannot create the pipe. Design first for the warning.
  Design 4.1o, 5.1p, 5.1q and design updates BI. Added by the owner (2026-12-08): after the
  PenDevo folder is moved, the user PATH entries of the old place are replaced at start (BI
  item 4), with a real test that moves a data folder.
  Done in 1630c76 (differences in design updates BI item 6). The DNS rule runs one elevated
  System32 `cmd.exe` with a chain of full-path `reg.exe add` calls (fixed values, the suffix
  limited to letters, digits, dots and dashes); Remove from system PATH runs System32 `reg.exe`
  elevated with quoted arguments and no `cmd` (`%`, quotes, `&` and `^` pass unchanged). The
  34.8 role check also runs when a PostgreSQL is re-attached. Real tests: the moved-folder PATH
  test and the DNS rule test (one UAC prompt) pass. Left over: the owner's hand checks.
- **34.11 CLI secrets, downloads, dependencies, CI (L10, L19, L20, M8 rest).** `describe` and
  `db create` mask passwords unless `--show-secrets`; Xdebug file names checked, download and
  unpack size limits; `cargo update` (serde_json, sha2, pin-project-lite), `deny.toml` and
  `cargo audit` in CI; release build in a read-only job, publish in a separate job, no cache
  shared with `catalog.yml`.
  Done in 55bea7b (design updates BJ). `describe` and `db create` hide passwords, passwords in
  URLs and secret `.env` values with the app's `••••••` mask; JSON keeps its field names and adds
  `secrets_hidden`. Download caps: catalog size + 5% + 1 MiB, the manifest size for self-update,
  64 MiB for Xdebug, 4 GiB otherwise; unpacked zip and tar.bz2 at most 50× the archive (1 to
  16 GiB). serde_json 1.0.157, sha2 0.11.3, pin-project-lite 0.2.19; `deny.toml`; `checks.yml`
  runs `cargo audit` and `cargo deny`; `release.yml` is checks, a read-only build without
  rust-cache, and a tag-only publish job with `gh` (softprops dropped). Left over: no unpack
  limit for PECL builds (pinned hashes) and for the two exes taken out of the update zip;
  PenDevo's own crates declare no licence; the next release run is the first real check of the
  new workflow (watch the draft's file names, and delete a draft before re-running publish).
- **34.12 Signed update manifest (M7).** Owner first, no code: immutable releases, a `v*` tag
  ruleset, the release environment needs the owner's approval, a narrow token. Then CI signs
  `pendevo-manifest.json` with an Ed25519 key held only in that environment and PenDevo checks it
  with a public key in the exe.
  Owner (2026-12-08): of the GitHub settings in `docs/releasing.md` only immutable releases is
  turned on; the tag ruleset, the `release` environment with approval, the Actions defaults and
  the narrow token are not needed yet. **Signing dropped** (owner, 2026-12-08): without a
  protected environment the key would be as easy to reach as the right to publish, so the
  update keeps SHA-256 checks with immutable releases (M7 accepted, noted in `SECURITY.md`).
- **Last:** `SECURITY.md` (what PenDevo does and does not do, accepted risks L21 and L22, how to
  report), the full suite, the milestone summary.
- **34.13 Leftovers (plan approved by the owner on 2026-12-09).** (1) Create user (2.4) and Edit access (2.5) show the PostgreSQL statements PenDevo
  really runs on a PostgreSQL instance (`CREATE ROLE ... LOGIN`, `GRANT ALL ON DATABASE`, the
  `public` schema grants, `CREATEDB` with `pg_read_all_data` and `pg_write_all_data` for All
  databases) instead of MySQL text; design first for the owner. (2) L3 rest: a new or edited
  domain or alias must end in the user's suffix or `.localhost` (others never resolve and get
  no certificate); a red line says why; saved projects still load. (3) PHP and Node get the
  PenDevo CA only when `ca.pem` matches the CA key; otherwise PHP keeps the plain bundle.
  (4) The unpack size limit also covers PECL builds and the two exes taken from the update
  zip. Order: design of (1), then (2) to (4) while the owner reviews it, then (1). Tests per
  part; a release build at the end.
  **✅ Done: (1) to (4) done 2026-12-09.** (1) `0d88ef2`: on PostgreSQL, Create user's note
  names `CREATE ROLE <user> LOGIN` and the grants `postgres::create_user` runs (2.4p; All
  databases 2.4pa: `CREATEDB`, `pg_read_all_data, pg_write_all_data`, not a superuser), and
  Edit access shows "Role that can sign in" and every statement of `postgres::change_access`
  for the instance's databases, `\connect` lines included (2.5p); designs 2.4p, 2.4pa, 2.5p
  and design updates BN approved by the owner. (2) `2d6c986`: the core
  refuses a new domain or alias outside the suffix and `.localhost` on create, save and
  duplicate (names the saved project already has are not checked, so old projects load and
  save); the Domain field, New project, Duplicate and the CLI already add the suffix, so only
  the project page's Aliases field could break it: a red line under it, Save greyed out, the
  footer note in red (design updates BM; the General tab has no design screen to compare).
  (3) `402d419`: `curl.cainfo`/`openssl.cafile` and `NODE_EXTRA_CA_CERTS` get the PenDevo CA
  only when `Authority::load` succeeds (`ca.pem` matches the key in `ca.json`); otherwise PHP
  keeps the plain bundle and Node gets no extra CA. (4) `4423616`: PECL zips and the two exes
  of the update zip unpack within the archives' limit (declared sizes and the bytes copied
  are both counted). Unit tests per part.

### Milestone 34 summary

Closed 2026-12-08. The review (`docs/security-review.md`: 2 high, 10 medium, 21 low) was done by
six independent agents with `cargo audit` and `cargo deny`, and the owner picked what to fix.
Imports and restores sign in as a user of the target database, never an admin (`DEFINER`
rewritten, `\restrict` on PostgreSQL, `--local-infile=0` and `secure_file_priv` on MySQL, the
client in a Job Object with no child process). Share routes refuse dot paths except
`.well-known`; Next.js listens on 127.0.0.1; backends and Adminer refuse requests that do not
come through the Web proxy (proxy key header, Adminer cookie). Meilisearch runs with its master
key on. PostgreSQL "All databases" users are no longer superusers. The local CA has name
constraints, a 3-year life with Renew, and suffixes limited to reserved ones. Elevated changes go
through System32 `reg.exe` with no `.reg` file, both exes load DLLs from System32 only, and the CLI
checks the pipe's owner. The CLI hides passwords unless `--show-secrets`; downloads and unpacking
have size limits; CI runs `cargo audit` and `cargo deny` and publishes from a separate tag-only
job. Signing of the update manifest was dropped by the owner: updates keep SHA-256 with immutable
releases (noted in `SECURITY.md`). MySQL 8's X Protocol port stays on 127.0.0.1 after the
override (36.12).
Full suite at the end (2026-12-08): core 942 (3 ignored), app 308 with snapshots, core
integration 61 (110 real tests ignored), cli 54 + 21, catalog tool 34, fakesvc 25 + 13; 0 failed.
Real tests: real_update 2/2, real_https 2/2 (the mixed-content test needs `npm_config_cache` set
to `E:\npm-cache` when run from Claude Code's shell: the Claude desktop app is an MSIX package,
so its child processes get Windows' AppData virtualization, and a new folder made through the
`%LOCALAPPDATA%\npm-cache` junction to `E:\npm-cache` is lost, so npm fails with ENOENT on
`_cacache\tmp`; the owner's own terminal installs normally, so it is not a PenDevo problem),
real_mysql_listeners 3/3.
Left: the owner's hand checks (HTTPS in Chrome, Edge and Firefox for 34.9; normal use for 34.10);
PenDevo's own crates declare no licence; the next release run is the first real check of the new
release workflow. The other leftovers (the PHP and Node trust files, the L3 suffix check, unpack
limits for PECL builds and the update zip's exes, the PostgreSQL text in Create user and Edit
access) were done in 34.13 on 2026-12-09 (`2d6c986`, `402d419`, `4423616`, `0d88ef2`).

## Milestone 36: End-of-life marks and updates from a very old PenDevo
Asked by the owner on 2026-12-06; comes after milestone 35 and before 34 (security review). Scope
agreed in chat on 2026-12-06; the steps are planned before work starts.

**A. End-of-life marks that do not go stale.** Today each catalog release keeps a fixed
`end_of_life` flag, worked out only when the user clicks Check for new versions, so PHP 8.2 still
shows as supported after 2026-12-31 until the next check.
- A release keeps the last day of support where it is known (PHP, Node.js and MongoDB from the
  built-in tables, MariaDB from its API, Composer from `maintenance-until`), and the app and the
  CLI compare it with today each time they show it.
- A release known to be end of life without a date (a MariaDB series the API no longer lists,
  Composer's `eol` flag, the older Git and Meilisearch lines) keeps a fixed mark; it cannot go
  stale, since a version never comes back into support.
- A new series missing from the built-in tables shows no mark (missing, never wrong).
- No outside end-of-life source (endoflife.date, Node's schedule.json): dropped by the owner.

**a. A very old PenDevo can still update itself.** The update runs in the old version's code,
which never changes, so every later release must fit what it expects.
- An update contract in `docs/update-contract.md`: the repository stays `pencodio/pendevo`; tags
  read as `vMAJOR.MINOR.PATCH`; every release has `pendevo-manifest.json` with `version`,
  `file`, `size` and `sha256` (fields may be added, never renamed or dropped); the zip is
  `pendevo-<version>-windows-x64.zip`; PenDevo stays two files, `pendevo.exe` and
  `pendevo-cli.exe`, at the top of the zip (an old updater copies only those); the new version
  keeps the restart hand-over (state file, `.old` files) an old one expects; a new version reads a
  data folder left by any older one.
- The release script checks the contract before it publishes and stops when it does not hold.
- Tests with saved samples from the first release: its Releases API answer and manifest still
  read, and its data folder opens in the new version with nothing lost.
- Real test: the first released `pendevo.exe` updates itself to the current build through a test
  GitHub server; the new version runs and the projects are still there (extends `real_update`).

**d. The catalog kept up to date by a GitHub Actions workflow** (owner, 2026-12-06). Until now
`assets/catalog.json` was updated by hand by Claude during milestone steps.
- A separate workflow, weekly and on demand, that only changes `assets/catalog.json`: the 14
  refreshed components through PenDevo's own refresh code (run from the command line), the five
  fixed ones (Apache, Nginx, MySQL, PostgreSQL, CA bundle) read from their download pages,
  downloaded, and pinned with their SHA-256, size and archive root (`scripts/pin-component.ps1`,
  also usable by hand); links that no longer download are reported or dropped; the catalog tests
  run. It opens a pull request listing what was added and removed; the owner merges. No build, no
  tag, no release, no auto-merge. A download page it can no longer read is reported (an issue),
  never skipped silently.
- The release workflow (on a tag) first checks that every link in `assets/catalog.json` still
  downloads, and stops when one does not.
- Agreed by the owner (2026-12-06): the end-of-life tables (PHP, Node.js, MongoDB) and the pinned
  PECL list move from the code into data files the same workflow updates (end-of-life dates read
  from php.net, the Node.js release schedule and MongoDB's support page), so no list is updated
  by hand any more.

**e. Template requirements kept up to date** (owner, 2026-12-06). The oldest Node.js each
template runs on (`templates::node_minimum`: Next.js, Nuxt, Vite and Laravel) moves from the code
into `assets/templates.json`, compiled into the exe like the catalog. The weekly workflow of d
reads `engines.node` of the `next`, `vite` and `nuxt` packages on the npm registry and puts
changes in the same pull request. As a safety net for an old PenDevo, after a template's scaffold
step PenDevo reads `engines.node` of the new `package.json`; when the chosen Node.js does not
fit, the create stops with a plain message naming the Node.js needed. Blank and Existing folder
projects are never blocked: there it is only a note, and any build (also one added by hand and
Rescan) can be picked.

**b. A notice when PenDevo is very old**, for example more than 6 months after its release date:
one line asking to update. Nothing is downloaded by itself.

**f. Renew the Local HTTPS CA** (owner, 2026-12-06). Settings › Local HTTPS always shows the
CA's last day ("valid until …") and a Renew button; under 90 days left the line turns to a warning.
Renew asks once (Windows asks twice: add the new CA, remove the old), makes a new CA, trusts it,
removes the old one; project certificates follow on the next proxy reload (they are made again when
signed by another CA). After Renew, a note that running projects calling other projects over HTTPS
need a restart. Project certificates are also checked once a day, so a PenDevo left running for
years never serves an expired one.

| Step | What | Status |
|---|---|---|
| 36.1 | End-of-life dates (A, and the tables of d): the PHP, Node.js and MongoDB tables move from the code to `assets/lifecycle.json`; a catalog release keeps its last day of support (or a fixed mark when only "end of life" is known); the app, the CLI (`end_of_life` in `--json` unchanged) and the archive rule compare with today when shown; tests with a clock past a date | Done: `assets/lifecycle.json` (schema 1), `support_until` plus a fixed mark per release, MongoDB/MariaDB archive by date; snapshots unchanged |
| 36.2 | The pinned PECL list moves from the code to `assets/pecl.json`; template Node.js minimums to `assets/templates.json` (e); the safety net after the scaffold step (stop with a plain message on templates, a note on Blank and Existing folder) | Done: `assets/pecl.json` and `assets/templates.json` (schema 1, npm ranges); after the scaffold (Next.js, Nuxt, Vite, Laravel) a `package.json` asking for a newer Node.js stops the create and removes its files as a Cancel does; Existing folder never blocked (the project page note) |
| 36.2a | AI support (owner, 2026-12-06): `pendevo help ai` and `pendevo help create` say to check versions with `pendevo components list <kind> --json` (or `create --dry-run --json`) before anything else, to let PenDevo download and check builds, and to ask the user before updating PenDevo or adding a build by hand; every `not_found` error of create, install and config names the next step in that order (an installed build that fits, `pendevo update --check`, adding by hand after asking). No buttons that write AI tools' instruction files: the user pastes Copy AI rules as today (owner decision of 2026-12-05 kept) | Done: a Builds rule in AI_RULES (help ai, Copy AI rules) and a Versions paragraph in help create; every version `not_found` (create, install, config, --php/--node/--js/--bun, repo ranges) comes from one message builder that names the installed builds, then `pendevo update --check` (ask before `--yes`), then a build by hand and `pendevo components rescan`; the JSON error stays `{kind, message}` |
| 36.3 | Local HTTPS: the CA's last day and Renew in Settings, the warning under 90 days, the daily project certificate check (f); design screen, preview and design-updates entry | Done: screens 4.1j ("Valid until 6 Dec 2036" and Renew), 4.1k (warning under 90 days) and 4.3 (the confirm), design updates AX; Renew stages the new CA, Windows adds it and removes the old one, then it replaces the old files and the proxy reload remakes project certificates; a No keeps the old CA (after a No to removing the old one, the new one is taken out again); project certificates checked once a day |
| 36.4 | Old PenDevo notice (b): the release date built into the exe; a one-line notice after 6 months; design screen, preview and design-updates entry | Done: `PENDEVO_RELEASE_DATE` set by `scripts/make-release.ps1` (none in dev builds); screen 1.1q, a slim warning line at the top of Projects more than six calendar months after the release day with Check for updates (runs the check, opens Settings › General › Updates), Hide for 30 days (kept in `update-check.json`) and × (until the next start); design updates AY; `pendevo version --json` and `update --check --json` add `release_date` and `old`. Follow-up (owner): the notice and the CLI "over 6 months old" text show only when no check (automatic or manual) found this PenDevo to be the newest in the last 30 days and no newer release is known; `old` stays the plain age and `up_to_date_checked` is added to the JSON |
| 36.5 | Update contract (a): `docs/update-contract.md`; `scripts/make-release.ps1` checks it before publishing; saved samples of the first release's API answer, manifest and data folder in tests; `real_update` from the oldest kept build to the current one | Done: no release published yet, so the samples (`crates/core/tests/samples/release-0.1`) have the 0.1 shape: Releases API answer, manifest and a data folder (settings, two projects, instances, builds.json, catalog cache, update-check.json), read and loaded with nothing lost; `scripts/check-update-contract.ps1` run by `make-release.ps1`, tested by `scripts/test-update-contract.ps1` (release workflow and cargo test); the oldest kept build is built from the commit in `oldest-kept-build.txt` (bd8d7ad until v0.1.0 is tagged) by `scripts/build-update-test.ps1` into `target\release-test\oldest` and updates to 9.9.9 with the projects kept |
| 36.6 | Catalog tool: a command-line tool (`crates/catalog-tool`) that runs PenDevo's own refresh code, reads the download pages of Apache, Nginx, MySQL, PostgreSQL and the CA bundle, pins new files (SHA-256, size, archive root), checks every link, reads `engines.node` of next, vite and nuxt and the end-of-life dates, pins the last patch of each older PHP series from windows.php.net archives (5.6.40, 7.0.33, 7.1.33, 7.2.34, 7.3.33 and on; owner, 2026-12-06: older builds may be offered with a SHA-256 PenDevo pinned, not only an official one), and writes the data files; `scripts/pin-component.ps1` for one file by hand | Done: `crates/catalog-tool` (`pendevo-catalog-tool update|lifecycle|templates|refresh|fixed|php-archives|pecl|links [--drop]|pin`, not in the release zip), parsers tested with saved pages in `crates/catalog-tool/samples`; Apache Lounge, EDB and curl.se downloads must match their published SHA-256, Nginx and MySQL get one computed by PenDevo; MySQL's download pages answer programs with HTTP 403, so new patches are asked for on cdn.mysql.com; Git and Meilisearch keep only the newest release; a page that cannot be read is an error (exit 2), dead links left are exit 3; the summary is Markdown. First run: PHP 5.6.40 and 7.0.33 (archive, `sha256_source` "pendevo"), the EDB -3 rebuilds of PostgreSQL 15 to 19, Redis 8.12.1, Adminer 6.3.2, apcu and imagick for PHP 8.6, the nuxt range; dead `releases/` links of PHP 7.1 to 7.3 and MySQL 8.0.46's archive link dropped; `real_php_archive` installs PHP 5.6 through the engine and runs `php -v` |
| 36.7 | GitHub workflows: the weekly catalog workflow (runs the tool, the catalog tests, opens a pull request or an issue when a page cannot be read); the release workflow checks every catalog link first | Done: `scripts/update-catalog.ps1` (the tool's `update --drop-dead-links`, only `assets/*.json` may change, then the `catalog::`/`templates::` core tests and the catalog tool's tests; result as `key=value` lines and exit codes, a page error always reported); `.github/workflows/catalog.yml` (Mondays 03:17 UTC and by hand, windows-latest) pushes changed data files to `catalog/update` and opens or updates the "Catalog update" pull request with the summary, or opens an issue labelled `catalog` (or comments on the open one) when a page cannot be read or the tests fail; never merges, tags or builds; `release.yml` runs the tool's `links` check before the build; `docs/catalog-updates.md` (needs "Allow GitHub Actions to create and approve pull requests"). First local run: no data file changed |
| 36.8 | Full suite and real tests; summary | ✅ Done: full suite 0 failed (core 770 (3 ignored), app 240 with snapshots, core integration 57, catalog tool 34, fakesvc 13 + 19, cli 45 + 16). Real tests, one at a time: real_cert_store 1/1 with the owner (two Security Warning prompts), real_dns_rule 1/1 (rule already set up, no UAC prompt), real_postgres 7/7, real_templates 6/6, real_update 2/2 (the oldest kept build bd8d7ad updates to 9.9.9 with the projects kept), real_php_archive 1/1, real_soak 2/2 in a 5-minute run, real_cli 5/6 and real_share 5/6 (the quick-tunnel tests hit Cloudflare's 429 limit on every run and on one retry each; the engine's quick tunnel passed on the retry, the named tunnel tests pass), real_services 11/12. No real test covers CA Renew (it would need four Security Warning prompts); it has unit tests only. Found, not fixed: `every_php_build_serves_four_requests_in_parallel` fails for PHP 5.6.40 and 7.0.33 (added in 36.6): their php-cgi ignores `PHP_FCGI_CHILDREN` on Windows (2 processes in the job, 4 requests of 2 s take 8 s), so a project on them serves one request at a time; PHP 7.1 to 8.6 pass. The spec's multi-process fallback ("If `PHP_FCGI_CHILDREN` has no effect on Windows") was never built since 9.4 found it unneeded; needs an owner decision |
| 36.9 | PHP 5.6 and 7.0 run requests one at a time on Windows (found in 36.8: their php-cgi ignores `PHP_FCGI_CHILDREN`, which Windows php-cgi honours only from 7.1). For these series PenDevo starts one php-cgi per worker on the project's reserved port block and Nginx and Apache spread requests over them; one Logs source for all of them. Tested hard (owner, 2026-12-06): parallel requests, restart after `PHP_FCGI_MAX_REQUESTS`, a killed worker, stop and restart with no process or port left behind, a changed worker count, a port of the block taken, Nginx and Apache, a long run | ✅ Done: for PHP below 7.1 (by the build's version) php-cgi runs as one process per worker on the reserved block (`PHP_FCGI_CHILDREN` not set), each in its own job with the usual crash rules; workers start one at a time (PHP 5.6 php-cgi processes that start together can crash in OPcache setup); a worker that ends cleanly (`PHP_FCGI_MAX_REQUESTS`) starts again at once outside the restart limit; exits are noted in `php-console.log`; Nginx gets an `upstream` (`least_conn`, `max_fails=0`), Apache a balancer (`bybusyness`, `retry=0`, balancer modules loaded only then); the Logs source shows `:9101-9104`; every worker is recorded for Re-attach (`php-cgi:2` and on). PHP 7.1+ unchanged. Tests: real_php_workers 6/6 (5.6 and 7.0, Nginx and Apache: 4 requests of 2 s in 2.0 s, sessions across workers, 1,200 requests with limits 50 to 87 and none failed, a killed worker back in 0.4 s with 0 failed requests, stop leaves no process or port, workers 4 -> 2 -> 6, 7.0 -> 8.4 -> 7.0, a taken port gives "port N is in use", engine records and Re-attach), real_services 12/12 (the parallel test now passes for 5.6 and 7.0), real_php_archive 1/1, real_cli 6/6, real_soak 2/2 in 5 minutes; workspace 0 failed |
| 36.10 | Slow database starts (owner, 2026-12-06: mysql84 was marked Crashed after the fixed 40 s wait during a cold start from an HDD while five other services started; a heavy database can take 10 minutes). MySQL, MariaDB, PostgreSQL and MongoDB wait as long as the server process is alive, up to 20 minutes; the row shows the time spent and the server's last log line while starting; Stop works at any time; a wait that runs out says the start took too long, never "Crashed" (Crashed only when the process ended); projects waiting for that database keep waiting. Also checked: one slow start never delays the state of other services shown on Running || ✅ Done: `runtime/slow_start.rs` (20-minute limit, `StartControl`); the supervisor stops a `slow_start` service at the limit (Stopped, "took longer than 20 minutes to start, so PenDevo stopped it", JSON adds `start_error`/`start_line`); Stop during Initializing/Starting/Restarting; tag "Starting · 2:31", strip chip "starting 2:31", last log line after 10 s (2.1t, design updates AZ); link wait limit 30 minutes. Running/Starting report: nuxt really was starting (HTTP wait, "Ready in 1m 37s"); the folder size after a start or restore moved off the engine thread. fakesvc 24/24 (5 new), real_services 13/13 (new MySQL slow-start test), workspace 0 failed |
| 36.11 | Redis and Meilisearch wait like the databases of 36.10 (owner, 2026-12-06): while the server process is alive, up to 20 minutes (a big RDB/AOF or index takes time to load); the same "Starting · 2:31" with the last log line, Stop at any time, "took too long" instead of Crashed; the tray keeps plain "starting" || ✅ Done: `runtime/redis.rs` (`start_redis`: Redis opens its port at once and answers `-LOADING` while it loads, so the start waits for a real `PING` answer, AUTH first when there is a password); Redis and Meilisearch specs are `slow_start` with the 20-minute limit (a Meilisearch import keeps its 4-hour limit); both use `StartControl` and `finish_start` like the databases, so Stop works during the whole start and a run-out start ends Stopped with "took longer than 20 minutes". UI unchanged (2.1t rows already generic; design updates AZ.6). Unit tests 4 new (fake RESP server, fake clock), fakesvc 25/25 (1 new: Redis load wait, Stop and limit), real_services 13/13 |
| 36.12 | MySQL 8 can be opened to the network through the override file (found in chat, 2026-12-07). Every database listens on 127.0.0.1 only, and the address is kept after the override file, except one: `mysqlx=OFF` is written before `my.override.ini`, so `mysqlx=ON` there opens the X Protocol port (33060), which MySQL binds to every address by default, so other machines on the network can reach it. Fix: the "Kept by PenDevo" part of `my.ini` pins `loose-mysqlx-bind-address=127.0.0.1` for MySQL 8 and later (`loose-` so a server that does not know the option only warns), and the new override file's comment lists it with the kept options; turning mysqlx on in the override still works, on this machine only. While at it, check the other options that open a listener and pin them the same way when they exist: `admin_address` (MySQL 8.0.14+, admin port 33062) and MariaDB's `extra_port`. MySQL 5.7 and MariaDB unchanged otherwise. Tests: `my.ini` snapshots for 5.7, 8.0, 8.4 and MariaDB; a real test that MySQL 8.4 with `mysqlx=ON` (and `admin_address=0.0.0.0`) in the override listens on 127.0.0.1 only (`listening_tcp_ports` / the listener list), and that 8.0.46, 8.4.13, 5.7.44 and MariaDB still start with no override. No UI change | Done (878f353): the kept options pin `loose-mysqlx-bind-address=127.0.0.1` on MySQL 8.0 and later, and the new override file lists `mysqlx-bind-address`. `admin_address` is not pinned: it has no "off" value (an empty one stops the server), and pinning it to 127.0.0.1 turns on the admin port 33062 for every MySQL 8 instance, so a second running instance fails to start (both checked on 8.4.13); the admin port stays off unless the user types an address. MariaDB `extra_port` has no address of its own and follows the kept `bind-address`. Real test `real_mysql_listeners.rs` (8.4 with `mysqlx=ON`, MariaDB 12.3 and 10.6 with `extra_port`, and 5.7.44, 8.0.46, 8.4.13, MariaDB 12.3.4 and 10.6.28 with no override) |
| 36.13 | Redirects leak the project's internal port (found in chat, 2026-12-07; do this next, right after 36.12). Opening a folder without its last slash (`joomla.test/administrator`, `wordpress2.test/wp-admin`) sends the browser to `http://joomla.test:8092/administrator/`: the project's Nginx answers with an absolute `Location` that has its own port (no `absolute_redirect off` in `assets/templates/nginx.conf`), and Apache does the same from `ServerName 127.0.0.1:<port>` (`assets/templates/httpd.conf`) and always writes `http://`. The browser then skips the Web proxy; WordPress keeps the port in every link (`WP_HOME` follows `HTTP_HOST`); over HTTPS the page falls back to http, and a shared site sends visitors to `http://<public host>:<port>/`, which does not open. Fix: the Web proxy rewrites a `Location` that points at a project's internal port (any host, http or https) into a relative path (`proxy_redirect` in every project route, the share routes included), so the browser keeps the name, port and scheme it used; this covers Nginx, Apache and Node dev servers at once. Also `absolute_redirect off;` in the project's `nginx.conf`, so opening the internal port directly stays on it. Check other absolute redirects Apache makes (mod_dir, `Redirect` in `.htaccess` is the site's own and stays). Tests: proxy config snapshots; real tests on Nginx and Apache for `/administrator` and `/wp-admin` (and a plain folder) through the proxy over http and https and through a share route: `Location` is relative or keeps the public host and scheme, never the internal port. No UI change.<br>Deeper check (2026-12-07, every line of the proxy, project Nginx and Apache templates and generators, plus a run of the real Nginx 1.30.8 as proxy and project server): (1) confirmed: the project Nginx answers `/administrator` with `Location: http://joomla.test:<backend port>/administrator/` even when the browser's `Host` carries the proxy's port; the proxy's default `proxy_redirect` only fixes `http://127.0.0.1:<backend port>/`, not the project's names. (2) Apache: from the config, `ServerName 127.0.0.1:<port>` with `UseCanonicalName Off` gives the same port, and its `http://` is never upgraded (not run: no Apache build cached). (3) Node projects whose `Host` the proxy rewrites to the `.localhost` twin (every share route of a Node project, and Nuxt locally): an absolute redirect the app builds from `Host` (for example Next.js middleware `new URL('/login', request.url)`) sends the visitor to `http://shop.localhost/...`, which does not open for a share visitor and changes the domain locally (cookies lost). (4) PHP on Nginx gets `SERVER_NAME` `_` (`server_name _;`) and on both servers `SERVER_PORT` is the backend port, so code that builds links from them is wrong; the proxy already sends `X-Forwarded-Port`. (5) The proxy itself makes no redirects today, but a relative `proxy_redirect` replacement is turned back into `http://<host>:<proxy port>/` unless the route has `absolute_redirect off`, which would send share visitors to http. Tested fix (real Nginx): in every route (project, share, Adminer) `absolute_redirect off;`, `proxy_redirect ~^https?://[^/]+:<backend port>(/.*)?$ $1;` and, for each `.localhost` twin the route sends, `proxy_redirect ~^https?://<twin>(:[0-9]+)?(/.*)?$ $2;`; results: folder redirect, Apache-style and twin redirects become relative, while `https://same-host/` (force-HTTPS apps), other sites and relative redirects pass unchanged. In the project Nginx also `absolute_redirect off;`, `fastcgi_param SERVER_NAME $host;` and `SERVER_PORT` from `X-Forwarded-Port` (the backend port when missing); in Apache `ServerName` without the port, checked against `SERVER_PORT` and DirectorySlash on a real Apache. Both kinds of share (quick `trycloudflare.com` link and the user's own domain) use the same share route (`share_route_conf`, one `<project>.share.conf`), so one fix covers both; the tests send each kind's public `Host` straight to the proxy (no Cloudflare, so its 429 limit does not matter), then one run through a real tunnel when Cloudflare allows it. Not covered on purpose: addresses a site keeps itself (WordPress `siteurl` without PenDevo's settings, already offered by M.7; Joomla `$live_site`; Laravel `APP_URL`) | Done: every proxy route (project, share, Adminer) has `absolute_redirect off`, `proxy_redirect` of the backend port and of each `.localhost` twin it sends to a path, and `proxy_redirect http://$http_host/ /` (Apache always writes `http://` with the browser's Host, so this keeps the browser's scheme; known limit: an app that sends https visitors to http on the same name loops); project Nginx: `absolute_redirect off`, `SERVER_NAME $host`, `SERVER_PORT` from `X-Forwarded-Port`; Apache: `ServerName 127.0.0.1` without the port and `SERVER_PORT` from `X-Forwarded-Port` (`ProxyFCGISetEnvIf`; `SetEnvIf` is overwritten). Real test `real_redirects.rs` (Nginx and Apache, `/administrator`, `/wp-admin`, a plain folder over http, https and both kinds of share Host; a stand-in Node app for the twin rule and pass-through). Left for the owner: one run through a real tunnel |
| 36.14 | QR code of a share link (owner, 2026-12-07), to open a shared project on a phone. The blue bar of a shared project (1.1i: "Shared at `<address>`" with Copy link, Open, Stop sharing) gets no new button (owner: keep the buttons few): **Copy link** copies the address as today and also opens a small popup under the button with "Link copied" (green check) at the top, the QR code of the public address (dark modules on white with a quiet zone, about 180 points, readable from a phone at screen distance), the address under it in code style, and the line "Or scan it with your phone's camera". The button keeps its label; no toast, the popup is the confirmation. It closes on a click outside, Esc, or when the share ends (the address of a quick link changes on every share, so the popup always shows the live address). Works for both kinds of share (quick link and own domain). The QR code is made in the app from the address (a small pure-Rust QR crate, no image files, no network), drawn as rectangles so it stays sharp at any scale. Design: a new screen 1.1r (the bar with the popup open), its design HTML and INDEX entry, a design-updates entry under O; preview and screenshot compared with the design. Tests: the QR code of a known address decodes back to it (a decoder in dev-dependencies only), the popup snapshot, closes when the share ends. No core change | Done: `ui/widgets/share_qr.rs` makes the code with `qrcode` 0.15 (encoder only, no other crate) and paints it as one mesh, each module a whole number of pixels (160 to 200 pt with the 4-module quiet zone); the popup opens under Copy link (flips above without room) and closes on a click outside, Esc, or when the share ends or its address changes. Screen 1.1r (1.1i in a 1100×840 window), design updates O.8. Tests: both kinds of address read back with `rqrr` (dev-dependency), 1.1r snapshot, Copy link opens and Esc closes, closes when the share ends. Left for the owner: scan the code from the screen with a phone |
| 36.15 | A share is called working only once its link really reaches the project (owner, 2026-12-07). Today the success notice comes when cloudflared prints the quick address (`runtime/tunnel.rs`) or when the named tunnel logs "Registered tunnel connection" (`runtime/cloudflare.rs`); nothing opens the public link, so the first visits often fail. The owner sees quick links fail in Chrome with an unknown-name DNS error while Firefox opens them (Firefox often asks Cloudflare's DNS over HTTPS; Chrome asks Windows, whose resolver and the ISP's may not know a brand-new `trycloudflare.com` name yet, and Windows keeps a "no such name" answer for minutes). Plan: (1) after the address, the share stays **Sharing…** while PenDevo opens `https://<address>/` itself every 2 s for up to 90 s; the share route adds a PenDevo header (for example `X-PenDevo-Share: <project>`), and only an answer that carries it counts, so a Cloudflare error page (530, 1033, 502) never counts as working; any status from the project counts (a 500 of the site is still the project). (2) The check never asks Windows' DNS: it resolves the name over DNS over HTTPS at Cloudflare (1.1.1.1) and connects to that address with the real name for TLS, so a too-early check cannot leave a "no such name" answer in Windows' cache that would then break the user's own browser. (3) When it answers: the success notice as today. When it does not within 90 s: the share is kept (Cloudflare may still finish), the Shared tag turns amber "Not reachable yet" and the blue bar says why in one line (Cloudflare not ready / name not found / no answer), with **Check again**, **New link** (quick link only: a new quick tunnel, often the fix) and Stop sharing, plus a hint for the owner's own browser: "If only your browser cannot open it, turn on Secure DNS (Cloudflare) in Chrome, or wait a few minutes." Check again runs the same check; Copy link and its QR code (36.14) still work. (4) The CLI `pendevo share` waits the same way and reports `reachable: true|false` with the reason in `--json`. Design: the amber state of the bar (new screen 1.1s) and its design-updates entry under O. Tests: fake HTTPS answers (with and without the header, Cloudflare error pages, no answer), DoH answer parsing, the 90 s limit with a fake clock, Check again and New link, the amber bar snapshot; a real run with a quick link and with the owner's domain | Done: `runtime/share_check.rs` looks the name up at `https://1.1.1.1/dns-query` (JSON; 1.0.0.1 as fallback; A, then AAAA) and opens `https://<address>/` at that IP with ureq (already used: a fixed resolver, no proxy, no redirects followed), so no new crate; the share route adds `add_header X-PenDevo-Share "<project>" always`. Engine: Checking, then Live (the success toast) or not reachable with the reason (a warning toast, the share kept); commands `CheckShare` and `NewShareLink`. While Check again runs, its button reads Checking… and the bar stays amber; the bar shows no Open in that state. CLI: `reachable` and `reason` in `--json`; `--timeout` covers the address only and the check gets 90 s + 30 s on top; `pendevo share` on a share that is not reachable checks again. Screen 1.1s, design updates O.9. Tests: local fake answers (header, 500, redirect, another project, Cloudflare 530/1033/502 pages, no answer), DoH parsing, the 90 s limit with a fake clock, engine Check again, New link and late answers, the bar's buttons, 1.1s and share route snapshots; the real quick-link run (`real_share::a_php_project_is_shared_through_the_engine_and_stops_with_it`) passed. Left for the owner: a run on the own domain, and Chrome with a brand-new quick link |
| 36.16 | Real check of Node frameworks through the Web proxy and a share (owner, 2026-12-07). 36.13 checked the Node rules with a stand-in app only. Build small real projects and send requests straight to the proxy (local name over http and https, and each kind of share's public `Host`, no Cloudflare): Next.js (template; trailing slash, `next.config` `redirects()`, middleware `NextResponse.redirect(new URL('/login', request.url))`, a Server Action POST, whose Origin check compares `Origin` with `X-Forwarded-Host`/`Host`), Nuxt (template; `navigateTo` on the server, `sendRedirect`, a form POST), Vite (template; `base` folder redirect), Express (`res.redirect` relative and built from `req.protocol`/`req.get('host')`, with and without `trust proxy`; `express.static` folder redirect), NestJS (Express adapter; `@Redirect`), Fastify (`reply.redirect`, `@fastify/static` folder redirect), Payload 3 (on Next.js, SQLite adapter; `/admin` to its login or first-user page, a login POST and its cookie), SvelteKit (`redirect()`, trailing slash, a form action POST with its CSRF Origin check) and Astro (trailing slash, `Astro.redirect`). Pass: every `Location` is relative or keeps the address the visitor used (name, port, scheme), never the internal port or the `.localhost` twin; POSTs are not refused for their Origin; login cookies are set. Findings that need a change become their own planned step; addresses an app keeps itself (`NEXTAUTH_URL`, Payload `serverURL`, `ORIGIN`) are not covered. Real test (ignored by default) reusing one npm cache; no UI change | Done (check): `real_node_frameworks.rs` runs nine pinned projects (Next.js 16.5.0, Nuxt 4.7.1, Vite 8.4.1, Express 5.3.0, NestJS 12.6.3, Fastify 5.12.8 with @fastify/static 11.0.0, Payload 3.94.2 with db-sqlite on Next.js 16.5.0, SvelteKit 3.5.0, Astro 7.4.14) on Node 24 through PenDevo's runner and the real proxy, each case as four visitors (`<name>.test` over http and https, a quick-link and an own-domain public `Host`); npm's own cache and the kept `node_modules` make a rerun take under a minute (first run about 11 min). 128 of 132 checks pass: every `Location` (trailing slash, `redirects()`, proxy/middleware `new URL('/login', request.url)`, `navigateTo`, `sendRedirect` relative and from `getRequestURL`, Vite `base`, `req.protocol`+host with and without `trust proxy`, static folder redirects, `@Redirect`, `reply.redirect`, SvelteKit `redirect()` and its relative `../about`, `Astro.redirect`, Payload's streamed admin redirects) is relative or on the visitor's address; Nuxt form POST, SvelteKit form action (its Origin check) and Payload REST login pass with their cookies, also through a share. **Finding (needs a step):** a Next.js Server Action through either kind of share answers 500 with no cookie: the share route sends `Host` and a rewritten `Origin: http://<name>.localhost` but `X-Forwarded-Host: <public name>`, and Next.js 16.5 compares the Origin host with `X-Forwarded-Host` ("Invalid Server Actions request"); locally it passes. Marked as expected failures in the test. Likely the same for Payload's admin UI on a share (its server functions are Server Actions; not checked). Not cases: Vite `/app` without its slash and Astro's missing trailing slash get the framework's own 404 page (no redirect in dev), so Astro is checked with a doubled slash |
| 36.17 | Next.js Server Actions fail through a share (found by 36.16, owner agreed 2026-12-07). The share route of a Node project sends `Host` and a rewritten `Origin` as the `.localhost` twin but `X-Forwarded-Host` as the public name; Next 16 compares `Origin` with `X-Forwarded-Host` and aborts the action (500, no cookie). Fix: a Node share route sends `X-Forwarded-Host` as the same `.localhost` twin it sends as `Host` (redirects built from it are already made relative by 36.13's twin rule); PHP share routes and local routes stay unchanged. Tests: share route snapshots; turn 36.16's expected failures into passes and rerun all nine frameworks of `real_node_frameworks` (every visitor) so nothing else breaks; add a Payload admin login through a share (its server functions are Server Actions). No UI change | Done: a Node share route now sends `X-Forwarded-Host` as the `.localhost` twin it sends as `Host` (`share_route_conf`, template value `forwarded_host`); PHP share and local routes unchanged (their snapshots too). `real_node_frameworks`: all nine frameworks, every visitor, 136 of 136 pass, including the Next.js Server Action and its cookie through both kinds of share and a new Payload case: after login, the admin server function (a Server Action, `slugify` with the cookie) answers on every visitor; with the old route it failed on both shares ("Invalid Server Actions request"). `real_redirects` passes |
| 36.18 | The project page shows a share like the Projects row, gets the terminal icon, and the share icon no longer stops a share (owner, 2026-12-07). (1) A shared project's page shows the same blue share bar as its open row (Shared at / Checking / Starting / Not reachable yet, with Copy link and its QR popup, Open, Check again, New link, Stop sharing), as its own band under the header, above the HTTP warning band, at the page's 32 px margins; one function draws it in both places. (2) The header gets the row's terminal icon button (same icon, tooltip and Open terminal command), left of Share for a Running project and left of Stop… for one started in a terminal. (3) While a project is shared, the share button in the row and in the header stays blue (blue outline) but does nothing: no click, no hover state, tooltip "Shared · stop it with Stop sharing in the blue bar"; the header button reads **Shared**. A share is stopped with Stop sharing in the blue bar or the ··· menu, which keeps its Stop sharing item. Design: a new preview of the project page while shared (1.3n) and design updates O (the "Share button next to Stop" note and a new O.10). Tests: snapshots of the header (running, shared, in a terminal), the new 1.3n preview and the row with a share; the shared share button sends no command | Done: `row::share_bar` is public and the project page draws it as a band under the header; the header uses the row's `terminal_button` (Normal size) and a shared share button built by the same function as the row's. `PenButton::inert` keeps a button's enabled look with no click, hover or pressed state and no hand cursor. Screen 1.3n (shop-api, Logs tab, shared on the own domain), design updates O.10. Tests: 1.3n and an in-terminal header snapshot (`1.3-in-terminal`, Open terminal sends its command), the running 1.3 headers updated with the terminal icon, 1.1i unchanged; the shared share button in the header and the row sends nothing and opens no dialog, while Stop sharing in the bar still stops |
| 36.19 | The terminal icon in every status (owner, 2026-12-07). Today the terminal icon shows only on Running and in-a-terminal rows and headers (from milestone 29, where it was tied to Share), yet a terminal needs no running project: `composer install`, `npm install`, migrations or `npm run dev` are often run before Start, and a stopped or crashed project only has ··· › Open terminal here. Change, in the Projects row and the project page header alike: the terminal icon (same icon, tooltip, command) shows for Stopped, Starting, Stopping, Crashed, Running and in a terminal, always right before the status's Stop/Start/Restart group in the same place (left of Share when running, else left of Stop, Stop…, Start or Restart; reading left to right: Open, Stop, terminal, Share, ··· as today). Not set up: the row keeps its "Open terminal" text button and gets no icon; the header gets the icon left of "Set start command". A project with a missing build shows no icon (Install takes the place as today). Check the row's actions column still fits the widest case (Crashed: Restart, View log, terminal, ···; Starting: Stop, View log, terminal, ···) and widen it only if needed. Docs: fix design updates O.1's out-of-date "There is no separate button in the row or the header", and update AG.4 and O.10 for the new rule. Tests: row and header snapshots for Stopped, Crashed, Starting and Not set up; the icon sends Open terminal from a stopped project; a missing build shows no icon | Done: `row_actions` and the header's `actions` add `terminal_button` for every status (the row skips Not set up), right after the status's buttons: Start, terminal; View log, Restart, terminal; View log, Stop, terminal; Set start command, terminal in the header; Install alone with a missing build. The actions column did not need to grow (the crashed row fits at 1100 and 1600 px). Design updates O.1, O.10 and AG.4 updated; the design HTML is unchanged, as in 36.18. Tests: header snapshots `1.3-stopped`, `1.3-crashed`, `1.3-starting`, `1.3-not-set-up` (Open terminal from the stopped header), the row icon of stopped blog-wp sends Open terminal, no icon for missing builds in 1.1l and 1.3i; 1.1g (Not set up rows) unchanged; 24 snapshots with stopped, starting or crashed rows or headers gain the icon |

Not done (owner, 2026-12-06): version lists of Apache, Nginx, MySQL, PostgreSQL and the CA bundle
read from outside (they have no official SHA-256 a program can read; new versions come with new
PenDevo releases, which a and b keep reachable), and MD5 checks (no source needs them).

**Summary (2026-12-06).** Milestone 36 is closed. End-of-life marks no longer go stale: a release
keeps its last day of support from `assets/lifecycle.json` (or a fixed mark when only "end of
life" is known) and the app, the CLI and the archive rule compare it with today. The PECL list and
the template Node.js ranges moved to `assets/pecl.json` and `assets/templates.json`, with a
safety net after a template's scaffold step; the AI rules and every version `not_found` error
name the next step. Local HTTPS shows the CA's last day with Renew and a warning under 90 days,
and project certificates are checked daily; a notice asks to update a PenDevo more than six months
old. The update contract (`docs/update-contract.md`) is checked before each release, and the
oldest kept build updates itself to the current one in `real_update`. The catalog tool
(`crates/catalog-tool`) and the weekly catalog workflow keep `assets/*.json` up to date through
pull requests the owner merges; older PHP (5.6.40, 7.0.33) is offered with a SHA-256 PenDevo
pinned. Full suite at the end: core 770 (3 ignored), app 240 with snapshots, core integration 57,
catalog tool 34, fakesvc 13 + 19, cli 45 + 16; 0 failed. Real tests pass, including
real_cert_store and real_dns_rule with the owner, except the quick-tunnel tests (Cloudflare's
429 limit) and PHP workers on 5.6 and 7.0. Left: PHP 5.6 and 7.0 run one request at a time (their
php-cgi ignores `PHP_FCGI_CHILDREN`): build the spec's multi-process fallback for them, or keep
it as a known limit, is for the owner to decide (since done in 36.9: one php-cgi per worker); CA Renew has no real test. Next are 37 (project
check), then 34 (security review), then 23 (user guide).

Steps 36.12 to 36.19 were added after this summary. All are done; 36.12 (2026-12-08) pins
`loose-mysqlx-bind-address=127.0.0.1` on MySQL 8 and later; `admin_address` is left alone (pinning
it opens port 33062 on every instance, so a second one cannot start) and MariaDB's `extra_port`
follows `bind-address`. Left for the owner: one share through a real tunnel (36.13), scanning the QR
code with a phone (36.14), a share on the own domain and Chrome with a new quick link (36.15).

## Milestone 38: Catalog refresh before the first release
Asked by the owner on 2026-12-07: after the security review (34) and right before the first
release, check once more for new versions of every component and update the catalog, so the first
release ships with current builds. If other work lands between 34 and the release (for example
23), this stays the last step before the tag.

| Step | What | Status |
|---|---|---|
| 38.1 | Run `scripts/update-catalog.ps1` (or the Catalog workflow by hand, then merge its pull request): the 14 refreshed components, the pinned ones (Apache, Nginx, MySQL, PostgreSQL, CA bundle), older PHP, PECL, end-of-life dates and template Node.js ranges, then the link check. Review `git diff assets` and the summary: new versions added with their SHA-256, dead links dropped, nothing removed without a reason. New lines on the download pages (a new major series) are listed for the owner to decide, never added by themselves. Then the catalog tests, a release build, and one real install of each component whose version changed (download, SHA-256 check, unpack, version check); commit the data files. After that, the release (`scripts/make-release.ps1`, which also checks every catalog link) | Done (bd96139, 2026-12-08): the only change is Meilisearch 1.59.0 to 1.60.0 with its official SHA-256 (1.59.0 is no longer listed); no page error, no dead link, no new major series. Real check: the download is 353,390,592 bytes, its SHA-256 matches and `meilisearch --version` says 1.60.0. Catalog tests pass |

### Milestone 38 summary

Closed 2026-12-09. v0.1.0 was released from 7cbe666
(https://github.com/pencodio/pendevo/releases/tag/v0.1.0). Before the tag, the Catalog workflow
(now allowed to open pull requests: the owner turned the setting on for the pencodio
organization and the repository) opened pull request #1 with newer builds (PHP 8.3.18 and
others), and the owner merged it. The first Build stopped in `cargo deny` because serde 1.0.229
was yanked; serde 1.0.230 fixed it, and the tag was moved to that commit before anything was
published. Left: the builds that pull request #1 changed had no real install check before the
release.

## Milestone 40: Start order on a slow disk
Asked by the owner on 2026-12-08 after a real failure: PenDevo opened from an HDD and started
everything at once; MySQL needed 90 s to start, and meanwhile the Web proxy (10 s limit),
Mailpit (15 s) and a Next.js project failed. Started again one by one, all came up.

| Step | What | Status |
|---|---|---|
| 40.1 | **Start order.** When PenDevo opens and after an update, the Web proxy and Mailpit start first, together; then the database and other instances one at a time, each once the one before runs, failed or ran out of time; when the last instance has settled, every project starts together. A failure never holds up the rest. The queue lives in the engine and moves on each tick (`engine/start_queue.rs`); a waiting instance or project shows as Starting. A Start of a waiting item starts it at once, a Stop takes it out; closing, Windows ending the session or exit clears the queue; a waiting project counts as running for "Restart projects that were running". **Longer waits.** The proxy, Mailpit, php-cgi and the project web servers wait for their port while their process is alive, up to 5 minutes (`SERVER_START_LIMIT`); a process that exits still fails at once with its log lines. Stop of the proxy or Mailpit during such a start ends it. The Node dev server keeps its own start timeout (Node tab, 120 s by default); Adminer keeps 15 s. Unit tests for the order, a failure not blocking, Start and Stop while waiting, clearing at exit, and the wait while alive | Done (1dfef76) |
| 40.2 | **Light instances first** (owner). Among the instances, Redis and Meilisearch start before MySQL, MariaDB, PostgreSQL and MongoDB; within each group the order of the instance list stays. `Engine::starts_light`, unit test | Done (0a02757) |
| 40.3 | **Start on first visit** (owner). Opening the link of a stopped project in the browser starts it; the Web proxy shows a start page (6.1, 6.1b, 6.1c) with each part and its state, and opens the project when it answers. Start with PenDevo stays as it is. Rules in design updates BL | Done (99fb885, 6cab6c5) |
| 40.4 | **One start queue for every database start** (owner). Every instance start PenDevo asks for by itself goes through the start queue of 40.1 with the light-first order of 40.2 (`Engine::starts_light`: Redis and Meilisearch first, then the heavy ones one at a time): the instances of Start with PenDevo, the Start with list of every project that starts (at open, from Start, from the browser of 40.3, after an update), and a restart after an instance setting change. An instance already starting or waiting is waited for, never queued twice. A project waits until all of its Start with instances have settled, then starts; one that failed ends the project as Crashed, as today. Start on the Databases page starts that instance at once, outside the queue. A queued instance shows as Starting in the app (BK) and as Waiting on the start page (6.1). Unit tests for the shared order and for two projects sharing an instance. Starts after 40.3 is done. Decisions: (1) `wait_for_links` queues the instances that neither run nor start (`Core::queue_instance_starts`) and waits for them; a queued instance counts as coming up, so a second project waits on the same start. (2) Instances queued by a project start do not wait for the Web proxy and Mailpit; only the start when PenDevo opens does (BK 1 unchanged, its projects still start once the queue's instances have settled). (3) The whole waiting list is put in order again with `light_instances_first` after each addition, so a Redis queued later starts before a MySQL that already waits; the instance that starts now is never interrupted. (4) The restart after an instance settings change stays outside the queue: it follows the user's Save on a running instance, as Start on the Databases page does, and queueing it would leave the instance stopped between its stop and its turn. The start of an instance after the user's Add instance download stays outside too. (5) An instance whose queued start failed is queued again when a later project start asks for it, a new try as before. (6) `InstanceView::queued` tells the start page that the instance's start has not begun: Waiting (grey ring), with no time; the app keeps Starting | Done (8a0e77d) |
| 40.5 | **Open while Starting, Restart opens the browser** (owner). A Starting project's row has Open · Stop · ··· like a Running one (Open opens its domain, where the start page shows the progress); Restart on a Crashed project, in its row and its page header, also opens the browser, as Start does. Only while the Web proxy runs, never for a terminal project. Screens 1.1x, 1.1y, 1.3u; rules in design updates BL 14 | Done (4f4802a, 513beb7) |
| 40.6 | **The start page shows at once** (owner, measured 2026-12-08). Windows refuses a connect to a closed 127.0.0.1 port only after about 2 s, so a stopped project's link showed the start page after 2 s. (1) Every project route with the start page (only when PenDevo's wake listener runs) gets `proxy_connect_timeout 300ms` in its `location /` and `error_page 502 504 @pendevo_start`; only a page load whose backend never took the connection (`$upstream_connect_time` is "-") gets the start page (`$pendevo_start_answer` map); other requests that never connected get a plain 502, also after the 504; a backend that took the connection and then failed keeps nginx's own 504 (read timeout) or 502, without the start page or `X-PenDevo-Fallback`. Share and Adminer routes have no start page and stay as they are. (2) The start page's own address `https://<domain>/__pendevo/starting` (`location =`, which wins over `^~ /__pendevo/`) is served straight from the file with `Cache-Control: no-store`, never asking the project's port; opened there, the page goes to `/` with `location.replace` when ready. Start on a Stopped project, Restart on a Crashed one, Open on a Starting project (row and page header) and the domain link of a Stopped, Crashed or Starting project open that address; a Running project's Open and link keep the plain address; tooltips keep showing `https://<domain>`. The app knows the routes have the start page from `SharedService::start_page` (the wake listener runs). Both start page answers carry `X-PenDevo-Fallback: start page`, so `pendevo start`'s HTTP check never takes them as the project's answer. Rules in design updates BL 15 | Done (b374745, f03f210) |


### Milestone 40 summary

Closed 2026-12-08. PenDevo no longer starts everything at once on a slow disk: when it opens, the
Web proxy and Mailpit start first, then the database instances one at a time with Redis and
Meilisearch first, then every project together. Every instance start PenDevo asks for by itself
(Start with lists, project starts, the browser) goes through the same queue, and servers wait up
to 5 minutes for their port while their process is alive. Opening the link of a stopped project
starts it: the Web proxy shows a start page with each part and its state (Waiting, Starting with
its time, done, failed with the last log lines and Try again) and opens the project when it
answers, over https and plain http. Start on a Stopped project and Restart on a Crashed one open
the browser; a Starting row has Open, Stop and a disabled Share in the places of a Running row;
the domain in the list and the project page is a link. Full suite at the end: 0 failed (see the
milestone 34 summary). Left: the owner's checks in real use (the start order from the HDD, the
start page, Open while Starting).

## Milestone 41: Fixes found while planning the guide
Asked by the owner on 2026-12-09, before the guide (23) is written: a read of the code for hidden
rules found places where the app, the core and the `pendevo` command do not agree. Each is fixed
so the guide describes one behaviour. Items 5 to 8 were reported by the review and are checked
first; one that turns out to be wrong is noted and dropped.

| Step | What | Status |
|---|---|---|
| 41.1 | **Domain on the project page.** Typing `x.localhost` while the suffix is `.test` saves `x.localhost.test` (`crates/app/src/ui/pages/project/other.rs`, `full_domain`); a typed `.localhost` is kept, as New project does (`templates/choices.rs`) | Built (2a64502): one rule in core, `domains::with_suffix`, used by the project page and `choices::full_domain` |
| 41.2 | **Default web server.** Settings › New projects › web server is never read: New project hard-codes Apache, and the CLI always picks Apache and ignores the Apache and Nginx default builds. Both follow the setting | Built (0500360): New project and `pendevo create` start from the setting (Apache still when the folder has .htaccess rewrite rules). Not real: the CLI already used the Apache and Nginx default builds (`pick_default`); only the kind was fixed |
| 41.3 | **Aliases on the project page** get the suffix added and are lowercased as in New project, so `www` becomes `www.<suffix>` instead of being refused | Built (f74d22e): `domains::typed_aliases`; an alias the project already has is kept as saved; field note updated; design-updates BO |
| 41.4 | **Import defaults.** The app ticks "Drop all tables" by default, the CLI does not; both get the same default, chosen in the step and written in design updates | Built (ab508d8): owner chose the app's default, Drop all tables with Back up first; `pendevo db import` now needs `--yes`, `--append` for a plain import, `--drop-tables` kept as a no-op; help and AI rules updated; design-updates BP |
| 41.5 | **`pendevo delete --permanent`** is allowed before the Recycle Bin refused, against its own help, and the core's "Delete it again…" message does not fit the CLI; the CLI follows the app's rule and the message fits both | Built (115c4e9): `--permanent` is refused until the Recycle Bin refused at the last delete; the core message now ends "The folder can now be deleted for good instead, which cannot be undone."; help says the refusal is remembered until a start or PenDevo closes |
| 41.6 | **Twin clash.** A project at `shop.test` and one at `shop.localhost` both claim `shop.localhost`; the clash check compares the `.localhost` twins too | Built (0ba485f): `domains::shared_name` in the core check (create, save, duplicate), parked-folder naming, `pendevo create` and `pendevo config`, and New project; a clash the saved project already had still saves; nothing checks at load, so such projects still load. The DomainTaken message no longer says "project project" |
| 41.7 | **Max log size** also applies to `pendevo.log` (today a fixed 10 MB, checked at start only) | Built (6741c84): rotated at start by the setting, and watched with the other logs while PenDevo runs |
| 41.8 | **`utf8mb4_0900_ai_ci`** is offered only on MySQL 8 and later, not on MariaDB | Built (df776ee): `databases::create::collations` and `pick_charset` filter by engine and version, in Create database and `pendevo db create` |

Done when: each item behaves the same in the app, the core and the CLI, with a unit test each;
touched screens previewed; a release build.

## Milestone 42: The app and the command agree, part 2
Agreed by the owner on 2026-12-09 (fix everything, with the fixes proposed). Found by two
read-only reviews of the app against the `pendevo` command; the second review's 50 points were
each checked again by a separate agent from the code alone (39 confirmed, 10 confirmed with a
correction, 1 needs a real test, none refuted). Each step starts by checking its items on the
code as it is; an item that is not real is noted and dropped. Unit tests per item; touched screens
get a design-updates entry and a preview; help text changes go with the code change.

| Step | What | Status |
|---|---|---|
| 42.0 | **Catalog snapshots.** Two core tests fail since the catalog update (Redis 8.12.2, MongoDB 9.0.9 have no saved config snapshot): check the generated configs are right and accept them | Built (310a910): snapshots for Redis 8.12.2 and MongoDB 7.0.50, 8.0.40, 8.3.18, 9.0.9; only the version line differs; stale snapshots removed |
| 42.1 | **No crash from `--timeout`.** A huge `--timeout` overflows `Instant + Duration` on the server and aborts the app (`panic = "abort"`). Cap `--timeout` in the CLI (a clear usage error above the cap) and use `checked_add` (or a capped deadline helper) at every server deadline: `command_pipe/control.rs`, `components.rs`, `databases.rs`, `share.rs`, `projects/create.rs`, `projects/config.rs` | Built (0c45b33): `--timeout` above 86400 s (24 h) is a usage error in the CLI; every server deadline goes through one overflow-safe helper capped at 24 h |
| 42.2 | **No import without a way back.** A drop-tables import (now the default) with `--no-backup` makes no backup and cannot roll back, against the help. `--no-backup` goes only with `--append`; the help says so | Built (906effd): `db import --no-backup` is refused without `--append`; help of `db import` and `db` updated. The app is unchanged: unticking Back up first there is the user's own choice, with the bold "No backup" line |
| 42.3 | **When the CLI goes away.** The server notices a closed pipe in every wait loop: a share started by the CLI is stopped when its client leaves before it is live; other tasks (import, restore, update, create, install) carry on and the CLI prints on Ctrl+C that the task goes on in PenDevo and how to follow it. The JSON result tells "still running" from "failed" (a new failure kind or field), with the exit code documented | Built (447dd26): each server connection watches its pipe; every wait ends when the client is gone, a share the CLI started is stopped before it is live (one started elsewhere is kept); timeouts answer the new error kind `still_running` (exit 1, in the help and AI rules); Ctrl+C prints what goes on in PenDevo. Control start/stop timeouts keep their per-target status in the JSON. The Ctrl+C note was not tried by hand |
| 42.4 | **Edits made at the same time.** Every save carries the version of what it was based on; the core refuses a save based on an older project, settings or user access, with a clear message, instead of silently reverting: `pendevo config` (reads before downloads, then saves the whole project), `park`/`unpark` (send all settings), Edit access (revokes a grant made meanwhile). The project page clears its "saving" state when the save is refused, so a later outside change shows the "changed elsewhere" band and never wipes the edits; Settings keeps refused edits instead of resetting them after 5 s. Restore keeps the picked backup: if it is gone, Restore is disabled with a line saying so, never another backup. Drop database and Delete user check the target still exists | Built (bba8836): `Save<T>` (value, the copy it was based on, a request id) for projects and settings, `based_on` for Edit access; the engine compares by value (ignoring what PenDevo keeps up itself) and keeps each outcome in `Snapshot::saves`. CLI `config`, PHP extensions, `park`/`unpark`, the project page, Settings (no 5 s timer) and Edit access (ticks follow a change made elsewhere) use it. Restore keeps its picked backup (2.7bg, design updates BQ); Delete user and Drop database refuse a target that is gone, Delete user closes when the user is gone |
| 42.5 | **The CLI reports the right result.** `pendevo config` matches its own save (by request id, not by name substring, not by any later warning); db commands follow only the task their own request started (refused requests are reported as refused); a CLI install of a build already downloading in the app follows that download | Built (55ea589): `config` matching was done in 42.4 (save outcome by request id). New `Command::Tracked` keeps the tasks a command started or why it was refused (`Snapshot::requests`); db backup/export/drop/import/restore follow only that task, `db create` reads its own refusal, and an install follows a download of the same build that already runs |
| 42.6 | **Confirmations.** `pendevo update --yes` never installs a version the user skipped unless it is named; `pendevo poweroff` needs `--yes`; Remove instance asks for the typed name and backs every database up first (as Drop database); Disconnect Cloudflare asks first; Restore in the app confirms also when drop tables is unticked | Built (0257885): `update --yes` leaves a skipped release unless `--yes <version>` names it (the check it runs keeps the skip; `--check` shows it again); `poweroff` needs `--yes`; Remove instance needs the typed name (2.9); new Disconnect Cloudflare dialog (4.4, no design file); Restore asks also without Drop all tables, "Back up and restore" (2.7br, no design file); design updates BR. **Not built, a question for the owner:** "backs every database up first" on Remove instance: a stopped or crashed instance cannot be dumped, so it needs a choice (start it to back up, require it running, or zip the data folder). Not tried by hand in the app |
| 42.6a | **No automatic backup before a drop.** Owner, 2026-12-09: the user is responsible for their data. Drop database (app) and `pendevo db drop` no longer make a backup first (the button says Drop, the typed name stays, the text says it cannot be undone and points to Backup); Remove instance makes none either (the "backs every database up first" item of 42.6 is dropped). Import with drop tables and Restore keep their backup: it is the way back when a load fails | Built (004a75f): Drop database (app) and `pendevo db drop` make no backup; the drop runs as its own task "Dropping <db> on <instance>" without Cancel (in-use check kept); dialog button Drop, text says it cannot be undone and points to the row's Back up button (preview 2.1dd, no design file); `db drop` result has backup null and empty undo; `db drop --no-backup` (never a flag) stays a usage error that now says a drop makes no backup and names `pendevo db backup`; Remove instance confirmed to make no backup; Import with drop tables and Restore keep their backup; design updates BV. Not tried by hand in the app |
| 42.6b | **No freeze on a tab's first visit from an HDD.** Owner, 2026-12-09: after a cold start each tab freezes for a moment the first time it opens; after closing and reopening PenDevo it does not (the owner checked), so the exe's code is paged in from the disk piece by piece on first use. After the first frame, a background thread reads the whole running exe once, in large sequential reads, so Windows holds it in its file cache; nothing on the first frame waits for it, and a read error is ignored. Same for `pendevo-cli.exe`? No: it is short-lived | Built (71b53b6): after the first frame `exe_warmup::start` reads pendevo.exe once in 2 MB sequential reads on a background-mode thread (lower CPU and disk priority); errors only at debug level; not for pendevo-cli.exe. Not tried by hand on an HDD |
| 42.7 | **Databases, app vs CLI.** `db create` makes a user by default like the app (`--no-user` to skip); `db restore` accepts only backups of that database (a dump path still works); `describe`/`list` show the project user and database like Copy URL, from the same URL code (no second copy); Redis URL shows the password masked; `pendevo stop` of a starting instance stops it; MongoDB `--user` is refused, not ignored; the app warns about running projects before drop and import like the CLI; collation remaps are reported by the CLI; the Import file box resolves only full paths | Built (17756c3): `db create` makes a user named after the database (`--no-user`); `db restore` refuses a backup file of another database; `describe` adds per database the user and URL of Copy URL (`logins`), `list` and `describe` URLs come from Copy URL's code with the password masked; `pendevo stop` of an instance that initializes, starts or restarts stops it at once; MongoDB `--user` on import/restore is refused; Drop database and the Import question show the running projects that start with the instance (2.7rp, no design file); mapped collations come back as a warning; the Import file box refuses a relative path; design updates BS. Not tried by hand |
| 42.8 | **Projects, app vs CLI.** Existing folder in the app detects Node.js and Bun, refuses empty and non-web folders, and names the project after a typed folder like the CLI; the folder clash check ignores case and a trailing slash in both; the project page refuses a port another program uses; Laravel cannot be set to Node "None" in the app; `config --domain` on WordPress offers the site address fix like the app; switching the web server type picks the same build in both (no download unless asked); `pendevo share` uses the connected Cloudflare domain by default like the app | Built (db2734b): Existing folder follows the folder (typed folder names the project; Bun, Node.js or PHP from what it holds; missing, empty and other-language folders refused); folder clash uses one check in both; the engine refuses a save with a new busy main port or a Laravel project without Node.js, and the page offers no None for Laravel; `config --domain` adds WP_HOME/WP_SITEURL on a WordPress site (`--keep-site-address` leaves it); `--web-server` without a version takes the installed build the page picks, never a download; `share` without `--host` uses the Share dialog's hostname while Cloudflare is connected (`--quick` for a quick link); design updates BT. No new preview: no fixture of Existing folder, text-only changes. Not tried by hand (needs Cloudflare and a WordPress site) |
| 42.9 | **System, app vs CLI.** `start/stop/restart --all` skip projects they cannot act on (in a terminal, not set up) and say so; `components install php` installs the CA bundle with it like the app; the CLI picks x64 when a version has both; `install nginx` starts the Web proxy like the app's install, and the "Install it on the Components page" messages name the CLI command too; "Clear view" clears only the view, not the log history; the Services page shows Waiting; `pendevo update` wording with a skipped version | Built (b171ee7): `--all` skips terminal and not-set-up projects with "Skipped …" (`skipped` in JSON); start/stop/restart waits that run out are error kind still_running (`timed_out`), the 42.3 carry-over; PHP brings the CA bundle; x64 first; the first Nginx starts the Web proxy; install messages name `pendevo components install …`; Clear view and the Logs tab's Clear hide lines in the view only; `update --check` no longer calls a version the newest while a newer one was skipped; design updates BU. **Not real:** the Services Waiting tag: a shared service never waits today, so the tag (added so the page and `list` agree) cannot show. Not tried by hand |
| 42.10 | **Help and AI rules match the code.** All 15 checked points: `update` without flags, `poweroff` and terminal projects, instance statuses in `list`, `create --name` default, `needs_yes` in the JSON help, `--timeout` on `db backups` and per command with its default, exit code for a missing exec build, `create` refusals, restore's strict dump check, `--url-rewriting` on Apache (refused or a warning), the general summaries and parser messages, undocumented options, the `--tail` cap. Plus a unit test that every option the parser accepts is in the help and every option in the help parses | Built (a4b7f1e): `update` without flags prints the last check (exit 0) unless a newer release is known (exit 2), and a skipped release is refused only with --yes (code and help); poweroff help says a terminal project is left; `list` names the instance statuses initializing, restarting, restoring; `create --name` default with --template is the template's name; `needs_yes` means the first usage form (in `help help`); `db backups` takes --timeout only with --delete (usage says so), every --timeout line names its default (`components rescan` added); exec/tools: missing build exit 1 `no_build` (help, exit codes, AI rules); `create` refusals listed; `db restore` names the dump programs it takes; `config --url-rewriting` on Apache is refused like the project page (`--web-server nginx` with it is taken); general help: `-y, --yes` incl. poweroff, `--project` for ext, parser messages for `--project`, `--yes`, `--timeout` and exec's help pointer; `create --start-on-open` was read and ignored, now refused; `db list --instance` documented; `--tail` cap 5000 in the help. New test `args/help_match.rs` reads the parser's option literals from its source. `help --json` 19895 bytes, limit 20 KB unchanged (the shared options no longer repeat their default, the --url-rewriting default reads auto). Not tried by hand |
| 42.11 | **Opening the app from the CLI.** The CLI says what will start with the app (start-on-open items, projects that were running) and that leftovers need a look in the window; it refuses to open PenDevo from an elevated shell (PenDevo is never meant to run as administrator) with a clear message; `pendevo exec`/`php`/tools use the running copy's data folder, and other commands say when the running PenDevo is another copy | Built (bb0820e): the engine keeps what it set going when it opened (`Opening`: services, start-on-open instances and projects, projects that were running, or the count of leftovers that hold everything back) and the hello carries it; a CLI that opened PenDevo prints "Starting with PenDevo: ..." or that leftovers wait for Re-attach or Stop in the window (text mode); an elevated terminal never opens PenDevo (exit 3, error kind `elevated`, core `this_process_is_elevated`); exec and the tools read the running PenDevo's data folder; every command that talks to PenDevo (and exec) notes on stderr when the running PenDevo is another copy; help and AI rules updated. Not tried by hand: the elevated refusal, the another-copy note and the opening lines need a real PenDevo |
| 42.12 | **Paths.** `create --folder` and every path option are made absolute and normalised (`.`/`..`, drive-relative `D:x`); `.cmd` tools in a UNC folder get a clear refusal or a mapped working folder; a `longPathAware` manifest for both exes; `--json` output stays readable in Windows PowerShell 5.1 (UTF-8 BOM-less with a documented `[Console]::OutputEncoding` note, or console code page set); the three messages with a run of spaces in `control.rs` | Built (2a8c91c): every path option (`create --folder`, `park`/`unpark`, the db file options) is sent full and normalised, `D:x` read from the current folder when it is on D: (else Windows' folder for that drive); a batch tool (`.cmd`/`.bat`) in a network folder is refused with a clear message (map the share to a drive letter) rather than mapped; one `longPathAware` manifest embedded in both exes through winresource next to the icon and version info (checked in the built exes, `cargo check --release` passes); `--json` output (and `logs -f --json` lines) is plain ASCII with `\uXXXX` escapes, so no code page or `OutputEncoding` note is needed; the three `control.rs` messages and a fourth of the same kind in `engine/databases/users.rs` fixed; help updated. Not tried by hand: Windows PowerShell 5.1 reading `--json`, a batch tool in a real network folder, a path over 260 characters |
| 42.13 | **Real test: another Windows user.** Start PenDevo as one user, then `runas` another user in the same session: check whether a second PenDevo starts and fights for ports; if so, the single-instance lock covers every user of the session (a mutex with a security descriptor, or Global\) and the second one says why it does not start | Deferred (owner, 2026-12-09): tried once with `runas`; the second PenDevo did not open, but it is not known whether it was refused or failed silently (no log found). Later: make a refused second start always say why |

Done when: every step is done or its items are noted as not real; the help test passes; the full
suite passes at the end (milestone end); a release build.

**Summary (2026-12-09).** Built: 42.0 to 42.12, plus 42.6a (no automatic backup before a drop,
owner's decision) and 42.6b (the exe is read into the file cache after the first frame, for
HDD cold starts). Not real: the Services Waiting tag (42.9). Dropped: the backup before Remove
instance (42.6a). Deferred: 42.13 (a second Windows user's start says why it does not open).
Full suite passed: core 980 + 61 (110 real tests ignored), app 339, CLI 69 + 21 + 34 + 25 + 13,
in 6.7 minutes; release built. Left for the owner by hand: the new confirmations, Drop without
backup, Cloudflare share default and WordPress `config --domain`, the elevated-shell refusal,
Windows PowerShell 5.1 reading `--json`, a path over 260 characters, the HDD cold start. No
design HTML yet for 2.1dd, 2.7bg, 2.7br, 2.7rp, 4.4, and 2.9 lacks the typed-name field.

## Milestone 43: Live reload for PHP projects
Asked by the owner on 2026-12-11: when a file of a running WordPress, Joomla or other PHP
project changes, the open pages update by themselves, so the owner (or an AI tool) edits a
theme and sees the result without pressing F5. A changed `.css` swaps in without a reload;
any other watched change does a plain reload. Rules, texts and limits: design updates BX;
screens 1.3v and 1.3vb.

What the code does today (checked on 2026-12-11):
- Every project route of the Web proxy sends `/__pendevo/` to the wake listener with the proxy
  key, the project's name and the scheme, `proxy_read_timeout 30s`
  (`crates/core/src/services/proxy.rs:361`, `wake_lines`), only while the listener runs. The
  share route has no such location (`proxy.rs:686`), nor has Adminer's (`proxy.rs:591`).
  `location /` is in `assets/templates/nginx-site.conf:13`.
- The wake listener is a blocking `TcpListener` with a thread per request
  (`crates/core/src/wake/mod.rs:111`); it reads one request, answers JSON with
  `Connection: close` and closes (`wake/mod.rs:147`, `:242`). It refuses requests without the
  key, through a tunnel or not same-origin (`wake/mod.rs:272`); only a GET of `status` may
  come without `Origin` (`wake/mod.rs:353`). The engine starts it (`engine/mod.rs:480`).
- The folder watch holds a non-recursive watch on each project folder
  (`crates/core/src/engine/folder_watch.rs:121`) and leaves out folders being moved or deleted
  (`folder_watch.rs:168`). notify 9.0.0 keeps one watch per path per watcher
  (`notify-9.0.0/src/windows.rs:319`), so a recursive watch of the same folder needs its own
  watcher; a full buffer comes as an event with the `Rescan` flag (`windows.rs:726`).
- `Behaviour` is `#[serde(default)]` (`crates/core/src/project.rs:445`), so a new field loads
  with its default from older project files. `needs_restart` restarts a running project for
  any change but start on open, Start with and the reinstall mark
  (`crates/core/src/engine/project_edits.rs:91`); `changes_route` lists what rewrites the
  route (`project_edits.rs:108`).
- The suggested start command is made for Node.js and Bun projects only
  (`crates/core/src/engine/projects.rs:194`); `Detected.scripts` holds script names, not their
  commands (`crates/core/src/templates/detect.rs:33`).
- The footer text "saving reloads the Web proxy; nothing else restarts" is given only for
  General and Proxy changes (`crates/app/src/ui/pages/project/mod.rs:448`).
- `pendevo config --start-on-open on|off` (`crates/cli/src/help/projects.rs:293`) is the
  pattern for a Behaviour switch in the command. `pendevo help --json` is 19895 bytes and a
  test keeps it under 20 KB (`crates/cli/src/help_json.rs:1069`).
- `crates/core/tests/assets/hot-reload-check.js` already drives headless Edge through the
  DevTools protocol, counts navigations and checks a CSS change without a reload (used by
  `real_laravel.rs`); `real_wake.rs` runs the proxy and the wake listener on the test ports.

Decisions (owner, 2026-12-11):
- CSS swap without reload; everything else a plain `location.reload()`, never DOM morphing.
  `.scss`, `.map`, images and other files do nothing.
- Batches with a quiet time; a batch with a reload file reloads once. On reconnect after
  PenDevo or the project started again, the page reloads once. Every open tab updates.
- A switch per project; only while it runs; never on share routes.
- The proxy injects `/__pendevo/live.js` with `sub_filter` and asks the backend for
  uncompressed answers; the channel is SSE on the wake listener; one recursive watch on the
  project folder itself, a fixed list of left-out folders, a full buffer counts as a change,
  no scan at start.
- A command for AI tools (`pendevo live on|off <project>`), `describe` shows the setting; a
  suggested `npm run watch` / `npm run dev`; small hints for `.min.css`, cache plugins and
  browser cache; a real test in headless Edge; the guide last.
- Out of scope: Dart Sass or any SCSS compile by PenDevo, DOM morphing, an error overlay or
  badge on the page, live reload for share visitors.
- Planner's choices for the coder (see BX): 200 ms quiet with a 2 s cap; tabs of one origin
  share one stream (Web Locks and a BroadcastChannel), because browsers allow 6 HTTP/1.1
  connections per host; a run id in the `hello` message, so a stopped project's open tab
  waits instead of loading the start page and starting the project again; a thread per
  stream with a small stack, at most 64 streams; a file in five reload batches in a row is
  left out (pages that write files on each load).

Decided by the owner on 2026-12-11 (every recommendation taken):
1. Default of the switch: on for new WordPress, Joomla and PHP Blank or Existing folder
   projects, off for Laravel (Vite reloads it), off for existing projects.
2. Only PHP projects get the switch (Node.js and Bun dev servers have their own hot reload
   through the proxy).
3. Admin pages (`/wp-admin`, `/administrator`) also reload (the editor's own "leave page?"
   question still guards unsaved posts).
4. The switch is the first row of the Behaviour tab (1.3v and 1.3vb).
5. Quiet time: 200 ms with a 2 s cap.
6. Left-out folders also include `storage`, `bootstrap/cache`, `var` and `wp-content/upgrade`
   (Laravel writes compiled views to `storage/framework/views/*.php` on page loads, which
   would reload forever).
7. `pendevo help --json` may grow to 22 KB (milestone 22's limit was 20 KB), so the command
   is `pendevo live on|off`.

| Step | What | Status |
|---|---|---|
| 43.1 | **The setting and the proxy route** (`pendevo-coder`). `Behaviour.live_reload` (serde default off); the default for new projects (decision 1) in the core, used by New project and `pendevo create`. `needs_restart` ignores it, `changes_route` counts it, so a save reloads the proxy and restarts nothing. `site_conf` adds the lines of BX 7 to a PHP project's local route when the switch is on and the wake listener runs: `Accept-Encoding ""` and the `sub_filter` in `location /`, `location = /__pendevo/live` (buffering off, 1 h), and `Cache-Control: no-cache` for `.css` and `.js` (a map in `nginx-proxy.conf`; the coder picks the form that keeps other answers' header, checked by `nginx -t` in a test). Share and Adminer routes never get them. Files: `project.rs`, `engine/project_edits.rs`, `services/proxy.rs`, `assets/templates/nginx-site.conf`, `nginx-proxy.conf`, `templates/choices.rs`. Unit tests: config snapshots on and off, the share route without them, `needs_restart`/`changes_route` | Done |
| 43.2 | **The channel and the page script** (`pendevo-coder`). In the wake listener: `GET /__pendevo/live.js` and `GET /__pendevo/live` (SSE) with the checks of BX 8; a thread per stream with a small stack, at most 64, a comment every 15 s, the stream ends when a write fails. A hub in the core that the engine publishes to (hello with the run id, change batches, off) and the streams read, per project. The client `assets/templates/pendevo-live.js` (`include_str!`, like the start page): CSS swap, reload, run id, retries, Web Locks and BroadcastChannel, console lines, a `window.__pendevoLive` counter of updates for the real test (BX 9). Files: `wake/mod.rs`, a new `crates/core/src/live/` (hub), the asset. Unit tests: the answers and their refusals, the stream's first lines, the cap, the hub's fan-out | Done |
| 43.3 | **The watch and the batches** (`pendevo-coder`). A recursive watch of the project folder (its own `notify` watcher, BX 10) while the project runs with the switch on and the proxy and listener run; ends on Stop, crash, switch off, and before a move, rename or delete (with `folders_to_watch`'s rule). Filter (kinds, left-out folders), quiet time and cap, a full buffer as one reload, file → URL path by the web root, the loop guard, the stale `.min.css` notice, the run id changes with each Running. The snapshot gets a live view per project (state, connected, hints) for the app and the command. Files: `crates/core/src/live/`, `engine/` (start, stop, save, delete, move), `api/projects.rs`. Unit tests with a fake clock for batching, the filter and URL mapping, the loop guard; a test that the watched folder can be renamed while watched | Done |
| 43.4 | **The Behaviour tab** (`pendevo-coder-sonnet`). The Live reload row of 1.3v and 1.3vb for PHP projects (switch, changed and Undo, status line, note, hint boxes), the new subtitle, the footer text of BX 4 (`save_note`). Fixtures and previews `1.3v` and `1.3vb`; compare with the renders. Files: `ui/pages/project/behaviour.rs`, `mod.rs`, `crates/app/src/dev/fixtures/` | Done |
| 43.5 | **The watch script** (`pendevo-coder-sonnet`). `detect` keeps the script commands; the watch script rule of BX 5 in the core (PHP projects, not Laravel), a command that adds the process and the install step, saves and answers with the notice; the blue bar and its button on the Behaviour tab; the folder hints of BX 6 read in `read_folder`. Files: `templates/detect.rs`, `engine/projects.rs`, `engine/project_edits.rs`, `api/commands.rs`, `behaviour.rs`. Unit tests for the script choice and the hints. After 43.4 (same file) | Done |
| 43.6 | **The command** (`pendevo-coder-sonnet`). `pendevo live [on\|off] [project]` per BX 11, through the save with its base (roadmap 42.4); `live_reload` in `describe` and `config` (text and JSON); help, `help --json` and its size test (limit raised to 22 KB, decision 7), the help/parser match test, the AI rules. Files: `crates/cli/src/args/`, `help/`, `output.rs`, `run_projects.rs`, `crates/core/src/command_pipe/`, `pendevo_command.rs`. After 43.3 (the live view) | Done |
| 43.7 | **Real test** (`pendevo-coder`). `real_live_reload.rs` with a new `crates/core/tests/assets/live-reload-check.js` (from `hot-reload-check.js`): a PHP project behind the proxy on the test ports (18000, 18443), its page with two stylesheets (`/css/site.css?ver=1`, `/css/other.css`) and `ob_gzhandler` output. In headless Edge: a CSS change swaps without a navigation and the page mark stays; a PHP change reloads once; five CSS files and one PHP file written together give one reload; three CSS files give one update; on HTTPS and on plain HTTP with a `.test` suffix (resolver rules); two tabs both update over one stream; Stop leaves the page waiting (no start page, the project stays stopped) and Start reloads it once; switch off gives `event: off` and a new load without the script; a request with a share route's host and `Cf-Ray` gets no script and no stream. About 6 to 10 minutes a run (PHP and Nginx downloads the first time); no clicks from the owner | Done |
| 43.8 | **User guide** (`pendevo-docs`): live reload in the project page chapter, the watch script, the hints, `pendevo live` in the command chapter. Last | Done |

Order: 43.1, 43.2, 43.3 one after another (Opus; they share the engine and the proxy code),
then 43.4 and 43.5 (Sonnet, the same file), 43.6 (Sonnet), 43.7 (Opus), 43.8. The Sonnet steps
are reviewed by `pendevo-reviewer` before they count as done. Only one agent runs tests at a
time.

Done when: the real test of 43.7 passes on Windows; with a real WordPress theme and a Joomla
template in Edge (owner, by hand, about 10 minutes with clicks): editing `style.css` swaps it
without a reload, editing a template `.php` reloads, two tabs both follow, a share link of the
same project shows no script; the Behaviour tab matches 1.3v and 1.3vb; `pendevo live on|off`
and the switch agree; the full suite passes; a release build.

### Milestone 43 summary

Built 2026-12-11, waiting for the owner's hand check. A running PHP project with Live reload on
updates its open pages by itself: the Web proxy adds `/__pendevo/live.js` to each page, the page
listens on one stream per browser through the wake listener, and a recursive watch of the project
folder sends batches (200 ms quiet, 2 s cap). A changed `.css` swaps in without a reload; `.js`,
`.php`, `.twig`, `.html`, `.ini`, `theme.json` and `joomla.asset.json` reload the page once. Never
through a share. The Behaviour tab has the switch (on by default for new WordPress, Joomla and
plain PHP projects), its status line, an "Add to On start" bar for a package.json watch script,
and hints for page-cache and minify plugins; a stale `.min.css` gives a notice. `pendevo live
on|off` and `describe`/`config` show and change the switch for AI tools. The real test in headless
Edge passes every check over https and plain http. Also: the project page's Save button reads
"Save" only when nothing restarts (design updates BX 4). Full suite at the end: 1648 passed, 0
failed. Left: the owner's hand check with a real WordPress theme and Joomla template (about 10
minutes); one unexplained `/__pendevo/start` request seen once on a cold Edge start in 43.7.

## Milestone 44: No live reload on admin paths

Asked by the owner on 2026-12-14, after milestone 43 put live reload in admin pages too. A
page in `/wp-admin` or `/administrator` could reload while the user fills in a form, or in the
middle of a plugin or extension install that writes `.php` files. The rule is design updates
BX 12; the drawings 1.3v and 1.3vb were approved on 2026-12-14.

Plan (main chat, 2026-12-14; small enough to need no planner run):

| Step | What | Status |
|---|---|---|
| 44.1 | **The setting, the proxy route, the command** (`pendevo-coder`). `Behaviour.live_skip_paths` (a list of path prefixes) next to `live_reload`; the defaults of BX 12 for new projects (`templates/choices.rs`, used by New project and `pendevo create`) and for projects loaded without the field (filled by the project's template after load, so an older WordPress project gets `/wp-admin, /wp-login.php`). Saving it restarts nothing and reloads the route (`needs_restart`, `changes_route`, `setting_changes`). The proxy: pages whose URL path matches a prefix (whole segments; `/admin` not `/administrator`) get no script; the stream and the `Cache-Control` rule unchanged; the coder picks the Nginx form (for example a per-route variable in the `sub_filter` text), checked by `nginx -t` in a test. The command: `pendevo live` prints the list, `--json`, `describe` and `config` give `live_skip_paths`, read only; the help and the AI rules say it is changed on the Behaviour tab. Real test: `real_live_reload.rs` (or `real_live_route.rs`) gets a page under a skipped prefix that has no script while the front page has it. Files: `project.rs`, `templates/choices.rs`, `engine/project_edits.rs`, `setting_changes.rs`, `services/proxy.rs`, `command_pipe/projects/live.rs`, `config.rs`, `crates/cli/src/help/`, `output.rs`, `pendevo_command.rs` | Done |
| 44.2 | **The Behaviour tab** (`pendevo-coder-sonnet`). The input of 1.3v and 1.3vb under the note, only while the switch is on, with the row's changed chip and Undo; the field in `SAVE_WITHOUT_RESTART_FIELDS`; fixtures and previews `1.3v` and `1.3vb` compared with the renders. Files: `ui/pages/project/behaviour.rs`, `mod.rs`, `crates/app/src/dev/fixtures/`. After 44.1; reviewed by `pendevo-reviewer` | Done |
| 44.3 | **User guide** (`pendevo-docs`): the field in the live reload part of the project page chapter, and the read-only list in the command chapter. Last | Done |

Done when: the real test of 44.1 passes; the Behaviour tab matches 1.3v and 1.3vb; the full
suite passes; a release build.

### Milestone 44 summary

Built 2026-12-14. Each PHP project has a list of path prefixes whose pages get no live reload:
WordPress `/wp-admin, /wp-login.php` and Joomla `/administrator` by default, also for projects
made before (filled from the template when loaded); Laravel and plain PHP empty. The proxy gives
those pages no script (whole path segments, case ignored), so an admin form or a plugin install
is never cut by a reload; the stream and the `Cache-Control` rule are unchanged. The Behaviour
tab has the input under the note (1.3v, 1.3vb); saving it reloads the Web proxy and restarts
nothing; Save refuses entries with characters other than letters, digits and `/ - _ . ~`.
`pendevo live`, `describe` and `config` show the list (`live_skip_paths`) and never change it
(owner). `real_live_route` checks skipped and kept paths against a real Nginx. Full suite: 1665
passed, 0 failed; release build made. Left: the owner's hand check in a real WordPress and
Joomla admin (a page under `/wp-admin` or `/administrator` no longer reloads; the front page
still does).
