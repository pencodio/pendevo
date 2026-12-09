# PenDevo security review (milestone 34)

Review date: 2026-12-07. Method: `cargo audit` and `cargo deny` (34.1); six independent read-only
reviews, one per area (34.2): local rights, network and shares, injection, secrets and the command
pipe, downloads and self-update, the local HTTPS CA. Each was cross-checked against outside
guidance (OWASP, Microsoft docs on UAC, ACLs, DLL loading and named pipes, ANSSI Rust guidelines,
RFC 5280, vendor docs). Serious findings were then checked by hand on the owner's PC; the
"Checked" column says how.

Severity is about crossing a boundary: from the internet or the LAN, from another Windows account,
from a file someone else made (a dump, an archive, a project), or up to admin. A program already
running as the same user can do most things as that user anyway, so that alone is low.

The owner picks, for each finding: **fix**, **later** or **accept**.

## Owner decisions (2026-12-07)

- **Fix:** H2 and M9 (steps 34.4, 34.5), M1 to M8, M10, M11, and the cheap lows L1, L3, L4 (with
  M6), L5, L6, L10, L19, L20. M4 also turns the key on for existing Meilisearch instances.
- **Accept:** L21 (was H1, folder permissions) and L22 (was H3, `root` and `postgres` without a
  password), with a note in `SECURITY.md`; L12 (proxy credentials) dropped.
- **Information only:** L14 (dev-server paths on Node shares).
- **2026-12-08:** M7 accepted after the GitHub part: immutable releases are on; the signed
  manifest, the tag ruleset and the `release` environment were dropped (`SECURITY.md`).
- **Later:** the other lows.

## Summary

| Id | Severity | Finding | Checked |
|----|----------|---------|---------|
| H2 | High | Importing a PostgreSQL dump runs commands hidden in it | live (psql 14.25) |
| L22 | Low (was H3) | `root` and `postgres` sign in without a password from this PC; accepted | code |
| M11 | Medium (from H3) | A PostgreSQL user with access to all databases is a superuser | code |
| M1 | Medium | `.env`, `.git`, `vendor/` and other files are served, also through shares | code |
| M2 | Medium | The elevated `.reg` import reads a file that can be swapped | code |
| M3 | Medium | The Next.js template listens on every network interface | code |
| M4 | Medium | Meilisearch has no key and answers any website | live (curl) |
| M5 | Medium | A hostile web page can reach Adminer and other local services (DNS rebinding) | code |
| M6 | Medium | The local root CA can sign any domain | code |
| M7 | Medium | Self-update trusts whatever the PenDevo GitHub account publishes | code |
| M8 | Medium | The release workflow uses third-party actions pinned by tag | code |
| M9 | Medium | MySQL/MariaDB imports run with every right on every database | live (MySQL 8.4) |
| M10 | Medium | The `pendevo` command does not check who serves the pipe | code |
| L1-L21 | Low | see below (L21, folder permissions, was high; lowered by the owner) | |

## High

### H2. Importing a PostgreSQL dump runs commands hidden in it
- **Where:** `crates/core/src/runtime/postgres.rs:553-640` streams the dump into `psql` as
  `postgres`; `crates/core/src/databases/import.rs:286-320` only comments out `\connect`,
  CREATE/ALTER DATABASE, owner and grant lines.
- **How:** a `.sql` with `-- PostgreSQL database dump`, `SELECT 1;` and `\! calc.exe` starts
  Calculator during the trial load. `\o |cmd`, `\copy ... to program`, and `RESET ROLE;` followed
  by `COPY ... TO PROGRAM` also work. Same kind of bug as CVE-2025-8714.
- **Checked (2026-12-07):** a throw-away PostgreSQL 14.25 cluster, PenDevo's own psql with the
  same arguments and the same input (`SET ROLE "<owner>";` then the dump). Both `\! echo ...` and
  `RESET ROLE;` + `COPY (SELECT 1) TO PROGRAM 'echo ...'` wrote their marker files.
  With `\restrict <key>` first, `\!` was refused but the `COPY ... TO PROGRAM` line still ran
  (still connected as `postgres`). Connected as the database owner with `\restrict`, both were
  refused ("must be superuser or a member of pg_execute_server_program").
- **Fix:** both are needed: send `\restrict <random key>` first (psql 17.6, 16.10, 15.14, 14.19,
  13.22 and later; 14.25 checked) and refuse imports with an older psql, and connect as the
  database owner instead of `postgres` with `SET ROLE`. Filtering lines is not enough (a
  meta-command can follow `;` on the same line).

### H3. PostgreSQL superuser signs in without a password from any local account

**Owner, 2026-12-07: split.** The password part became L22 (accepted, like L21: only another
account on the PC gains from it, and M5 closes the web page path through Adminer). The
"All databases makes a SUPERUSER" part became M11 (fix): a shared project with an SQL injection
and such a user lets a visitor run commands on the PC through `COPY ... TO PROGRAM`. The text
below is the original finding.
- **Where:** `crates/core/src/services/postgres.rs:171-180` writes `trust` for `postgres` from
  127.0.0.1 and ::1. "All databases" access also makes a user SUPERUSER
  (`crates/core/src/databases/postgres.rs:186-196`).
- **How:** another Windows account runs `psql -h 127.0.0.1 -U postgres -c "COPY (SELECT 1) TO
  PROGRAM 'calc'"`; the command runs as the PenDevo user. An SQL injection in a shared project with
  an "All databases" user reaches the same.
- **Related (medium):** MySQL root has an empty password (`runtime/mysql.rs:313-339`). Checked on
  MySQL 8.4: `@@secure_file_priv` is NULL, so `INTO OUTFILE` is off and the damage stays inside the
  databases. MariaDB's default is empty (no limit), so there it can write files (not checked live).
  MongoDB, Redis and Meilisearch are open too (data only). Same as XAMPP and Laragon, but those are
  not a reason to keep it.
- **Fix:** a random `postgres` password kept with DPAPI (the plumbing exists for other
  passwords) and `scram-sha-256` for everyone; a random root password at init; `secure_file_priv`
  set to a PenDevo folder in `my.ini`; "All databases" without SUPERUSER.

## Medium

### M1. `.env`, `.git`, `vendor/` and other files are served, also through shares
- **Where:** `assets/templates/nginx.conf:58-61` and `httpd.conf:45-47` deny only `.ht*`;
  `httpd.conf:40` has `Options Indexes`. The web root is the whole project for Blank, WordPress,
  Joomla and any Existing folder that is not Laravel (`templates/mod.rs:229-243`,
  `templates/detect.rs:89-101`). `--write-env` writes `.env` and `.env.bak` there, with database,
  Redis and Meilisearch (master) keys. The share route adds no filter
  (`services/proxy.rs:416-505`).
- **How:** Blank project with `.git` and `.env`, share it, open `https://<x>.trycloudflare.com/.env`
  and `/.git/config`. With Apache, `/vendor/` shows a file list.
- **Fix:** deny dot files and folders except `.well-known` in both templates; `Options -Indexes`;
  on share routes also deny `vendor/`, `node_modules/`, `composer.*`, `package*.json`, `*.sql`,
  `*.bak`, `*.log`, `*.zip`; warn in the share dialog when the served folder holds `.git` or `.env`.

### M2. The elevated `.reg` import reads a file that can be swapped
- **Where:** `engine/dns_rule.rs:113-136`, `engine/terminal_path.rs:450-472`, `nrpt.rs:111-151`,
  `platform/windows/registry.rs:283-330`.
- **How:** PenDevo writes `<data>\etc\...\*.reg` and runs `reg import` elevated through `cmd.exe`.
  The UAC prompt shows only "Windows Command Processor"; while it waits, another program rewrites the
  file and gets any HKLM write. With L21 another account can do it; a same-user program
  gains only a UAC bypass, which Microsoft does not treat as a boundary.
- **Also:** `cmd.exe` (`nrpt.rs:146`) and `explorer.exe` (`engine/open.rs:24`) are bare names.
- **Fix:** put the data on the elevated command line (`reg.exe add` calls with full System32
  paths) instead of a file; build every System32 path with `GetSystemDirectoryW`.

### M3. The Next.js template listens on every network interface
- **Where:** `crates/core/src/templates/mod.rs:244-251` runs `npm run dev -- -p {port}` /
  `bun run dev -p {port}` without `-H 127.0.0.1`. `next dev` ignores `HOST` and listens on `[::]`.
  `templates/detect.rs:147` (Existing projects) already passes `-H`.
- **How:** start a Next.js project; `netstat -ano | findstr :<port>` shows `0.0.0.0`/`[::]`; once
  the firewall prompt is allowed, the LAN can reach it.
- **Fix:** add `-H 127.0.0.1` to both commands; migrate existing projects' saved commands.

### M4. Meilisearch has no key and answers any website
- **Where:** `crates/core/src/databases/config.rs:149` sets `master_key: false` by default.
- **How (checked):** `curl -H "Origin: https://evil.example" http://127.0.0.1:7701/indexes`
  returns 200 with `access-control-allow-origin: *`. Any page in Firefox can read and delete the
  data; Chrome and Edge ask the user first (Local Network Access).
- **Fix:** master key on by default with a generated key (DPAPI storage and `MEILI_MASTER_KEY`
  delivery exist already).

### M5. A hostile web page can reach Adminer and other local services (DNS rebinding)
- **Where:** Adminer runs on `php -S 127.0.0.1:<port>` on a predictable port
  (`runtime/shared.rs:308-360`); its `index.php` overrides `login()` to return true
  (`databases/tools.rs:68-81`). Mailpit and project backends (`server_name _`) accept any Host.
  The proxy on port 80 is fine (an unknown Host gets a static page).
- **How:** a page rebinds its name to 127.0.0.1, opens Adminer, logs in as root with an empty
  password (H3) and runs SQL. Adminer can also be pointed at other servers (SSRF).
- **Fix:** Adminer allows only known Host values and needs a per-run secret cookie; the `login()`
  override only for PenDevo's own instances; backends answer 403 for unknown Hosts; Mailpit behind
  `--ui-auth-file` or only through a proxy route. H3's passwords remove most of the damage.

### M6. The local root CA can sign any domain
- **Where:** `crates/core/src/certs.rs:190-204` sets no name constraints.
- **How:** any program running as the user decrypts `ca.json` with one DPAPI call and can then
  fake any HTTPS site (bank, mail) to this user; Edge and Chrome accept it with no warning. An old
  copy plus the user's DPAPI master key works too, until 2036.
- **Fix:** a critical nameConstraints extension allowing only `localhost` and the current suffix
  (plus 127.0.0.0/8 and ::1 if IP names are added). Changing the suffix then needs a new CA; the
  existing Renew flow does that (two Windows prompts). To check before shipping: Windows, Chrome,
  Edge and Firefox enforce it on a test root.

### M7. Self-update trusts whatever the PenDevo GitHub account publishes
- **Where:** `crates/core/src/update/manifest.rs`, `update/check.rs:277-389`: the update zip is
  checked only against `pendevo-manifest.json` from the same release.
- **How:** anyone with `contents: write` on pencodio/pendevo (including the token on the owner's
  PC) can publish a release that reaches every user who clicks Update. Publishing `v999.0.0` would
  also block later genuine updates.
- **Fix:** see "Self-update hardening" below.

### M8. The release workflow uses third-party actions pinned by tag
- **Where:** `.github/workflows/release.yml` (job with `contents: write`); `rust-cache` is shared
  with the weekly `catalog.yml`, which fetches data from many outside sites.
- **Fix:** pin actions to commit SHAs; build in a read-only job and publish in a separate small
  job; do not share the cache between the two workflows.

### M9. MySQL/MariaDB imports run with every right on every database
- **Where:** `runtime/mysql.rs:665-700`, `:836-854`; `databases/admin.rs:345-363` (`pendevo_admin`
  has all rights including FILE); `assets/templates/my.ini` sets no `secure_file_priv`.
  `--binary-mode` already blocks `\!`.
- **How:** a dump from someone else creates admin users or changes other databases (the `USE`
  rewrite is line-based, not a boundary). On MariaDB (`secure_file_priv` empty by default) it can
  `SELECT ... INTO OUTFILE` a `.bat` into the Startup folder. Checked: MySQL 8.4 has
  `secure_file_priv` NULL, so the file part does not apply there.
- **Fix:** `secure_file_priv` in `my.ini`; import with an account that has rights on the target
  database only; `--local-infile=0` on the client.

### M10. The `pendevo` command does not check who serves the pipe
- **Where:** `command_pipe/client.rs:70-90`, `platform/windows/pipes.rs:255-270`. The name
  `\\.\pipe\PenDevo-<SID>` is predictable.
- **How:** another account creates the pipe before PenDevo starts. PenDevo then cannot serve it
  (it only writes an INFO line, `app/main.rs:172-179`); the fake server sees every request
  (including `--password` values) and can answer with forged text that an AI agent may follow.
- **Fix:** the client checks the server's process token SID (`GetNamedPipeServerProcessId`) or the
  pipe owner; the app shows a visible warning when it cannot create the pipe.

## Low

- **L1** `ca.pem` is not checked against the key in `ca.json` (`certs.rs:410-436`,
  `engine/https.rs:336-349`); with L21 another account swaps it before the user trusts it. Fix:
  check that the public keys match on load.
- **L2** Deleting the PenDevo folder (no uninstaller) leaves the root CA trusted until 2036; roots
  from other data folders are never cleaned. Fix: list other "PenDevo Local CA" roots and offer to
  remove them; add `pendevo https remove`.
- **L3** The core accepts real country domains as the suffix (`be`, `ly`, `ch`); the deny list in
  `domains.rs` has 40 TLDs and `project.rs:137` does not require the configured suffix. Fix: allow
  only reserved suffixes (test, localhost, example, internal...) and require the suffix in core.
- **L4** The CA is valid 10 years. A 2-3 year CA with the existing Renew warning limits old copies.
- **L5** No DLL search hardening for `pendevo.exe` and `pendevo-cli.exe`. Fix: link with
  `/DEPENDENTLOADFLAG:0x800` and call `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`.
- **L6** Start runs project install commands through `cmd /c` in the project folder with bare tool
  names (`runtime/project.rs`), so a repo's own `npm.cmd` runs. `runtime/exec.rs` already avoids
  this. Fix: full tool paths or `NoDefaultCurrentDirectoryInExePath=1`.
- **L7** Backup and export use database names from the server without validation
  (`engine/databases/backups.rs:165`, `databases/backup.rs:61-95`, `runtime/postgres.rs:376`,
  `runtime/mysql.rs:544-556`): `..\` leaves the backups folder, `=` makes pg_dump read a connection
  string, a leading `-` becomes a mysqldump option. Fix: validate, pass names after `--`.
- **L8** `document_root` goes into the Nginx and Apache config unescaped (`services/nginx.rs:59`,
  `services/apache.rs:82`); `"`, a line break or `$` in a folder name changes the config. Fix:
  refuse those characters in core; escape `$`.
- **L9** PostgreSQL `CREATE ROLE`/`ALTER ROLE` send the password in plain SQL
  (`databases/postgres.rs:131,228`); it can end up in the server log. Fix: send a SCRAM verifier.
- **L10** `describe`, `describe --json` and `db create` print passwords (`answers.rs:437-475`), so
  they land in AI transcripts. Fix: mask by default, `--show-secrets` to show.
- **L11** Compass gets `mongodb://user:password@...` on its command line
  (`databases/tools.rs:357-366`); the CLI takes `--password` as an argument.
- **L12** Download-proxy credentials are stored in clear in `settings.json` and shown in the
  settings-change list and an error message. Fix: DPAPI, mask in the UI. **Owner, 2026-12-07:
  dropped (accepted as is).**
- **L13** If the user runs PenDevo as administrator, unelevated programs can drive it through the
  pipe (UAC bypass only). Fix: refuse clients with a lower integrity level, or warn.
- **L14** Sharing a Node project exposes Vite `/@fs/`, `/__open-in-editor` and Next's
  `/__nextjs_launch-editor`, `/__nextjs_original-stack-frame`, because the share route rewrites
  Host and Origin (`services/proxy.rs:466-497`). Fix: 404 for those paths on share routes.
  **Owner, 2026-12-07: lowered to information only, no change.** A shared dev server shows the
  project's source anyway; current Vite builds refuse `/@fs/` outside the allowed folders, and
  blocking `/@fs/` would break monorepo pages; the editor paths only open a file locally.
- **L15** Share visitors reach PHP apps as 127.0.0.1, so `Require local` and IP-gated debug pages
  become public. Fix: pass `Cf-Connecting-IP` and use `real_ip`/`mod_remoteip`.
- **L16** Shares and local traffic use the same proxy listener; an unmatched share request gets the
  default page that lists every project (`runtime/tunnel.rs:61`, `runtime/cloudflare.rs:519-536`,
  `assets/templates/nginx-proxy.conf:39-49`). Fix: a separate loopback port for tunnels with a
  404 default.
- **L17** `display_errors` on and `xdebug.start_with_request=yes` also apply to share visitors
  (paths and stack traces shown; a breakpoint hangs the shared site). Fix: a note in the share bar,
  or switch both off while a project is shared.
- **L18** "Check for new versions" and the live Xdebug page can replace a hash already pinned in
  the binary (`catalog/mod.rs:371-416`, `engine/xdebug.rs:284-308`). Fix: keep the built-in hash
  and warn when they differ.
- **L19** The Xdebug file name from xdebug.org is joined into paths unchecked
  (`engine/xdebug.rs:128-184`, `:344`, `:362`); `../` writes outside the PHP folder (needs a
  compromised xdebug.org). No size limit on downloads or unpacking (`catalog/download.rs:359-423`).
  Fix: `is_safe_name` on the name; cap at the known size and limit the unpacked total.
- **L20** Dependencies: `serde_json` 1.0.154 has RUSTSEC-2026-0649 and RUSTSEC-2026-0650 (stack
  overflow on deep JSON; the pipe and downloaded lists are parsed with it), fixed in 1.0.157;
  `sha2` 0.11.2 (download hashes) and `pin-project-lite` 0.2.18 are yanked. Fix: `cargo update`;
  add `cargo audit` and a `deny.toml` to CI.
- **L21** (was high; lowered by the owner on 2026-12-07) PenDevo's folder can be changed by every
  local account. `crates/core/src/paths.rs:21-60` uses the exe's folder and sets no ACL; a folder at
  the root of a drive inherits `Authenticated Users:(OI)(CI)(M)` (checked with `icacls` on
  `E:\pendevo` and a service exe). Another Windows account could replace `pendevo.exe` or a service
  exe (code runs as the user), swap the `.reg` file before an elevated import (M2) or `ca.pem` (L1),
  and read backups, database files, TLS keys and the Cloudflare `cert.pem`. Only matters on a PC
  shared with accounts the user does not trust. XAMPP (`C:\xampp`) and Laragon (`C:\laragon`) have
  the same inherited ACL (`C:\` gives Authenticated Users the same Modify right) and do nothing
  about it. Decision: no code change; `SECURITY.md` advises a folder only the user can write on a
  shared PC. Possible later fix: a protected DACL (user, SYSTEM, Administrators) on `<root>` with
  `SetNamedSecurityInfoW`.

## Information only

- DPAPI does not stop code running as the same user (inherent); the CA key and project keys in
  memory are not wiped (`zeroize` is cheap).
- Child processes start in the project folder; a project could plant DLLs, which adds nothing when
  its own code runs anyway.
- The `Local\PenDevo` mutex can be taken by another account in the same session (blocks start
  only).
- `date.timezone` goes into php.ini unescaped (user's own input); `activate.cmd` `set "NAME=value"`
  can be broken out of with `"` in a value; the environment block does not refuse `=` in names.
- Apache piped logs use `"|..."` (through cmd.exe); `"||..."` avoids the shell. The cloudflared
  YAML does not escape `'` in the credentials path. The CMS download file name comes from the URL.
  The two `.env` quoting helpers differ.
- Share URLs are written to `pendevo.log`; the pipe starts one thread per connection with no limit;
  CLI output does not strip terminal control sequences.
- cloudflared's loopback metrics `/quicktunnel` reveals the share hostname to a rebinding page; the
  `X-PenDevo-Share` header tells visitors the local project name.
- The tar extractor accepts `file:stream` names, DOS device names and trailing dots (zip 9.9
  refuses them). An entry with no hash installs unchecked (only possible from a hand-written
  `catalog.extra.json`); WordPress still accepts SHA-1. No certificate revocation check (fails
  closed, which is right). Scaffolders run `npx --yes ...@latest`.
- `cargo deny`: crates.io only, all licences permissive. egui 0.36 is pulled in only by
  `egui-phosphor` next to 0.37. `zbus`/`zvariant` (unmaintained) are not in the Windows build.
  **PenDevo's own crates declare no licence and the public repo has no LICENSE file**: the owner
  should choose one before release.

## Checked and fine

- Process start: full program paths, an explicit environment, strict handle inheritance, Job
  Objects; CreateProcessW and batch argument quoting follow Microsoft's rules and the Rust fix for
  CVE-2024-24576.
- The command pipe server: protected DACL for the user's SID only, `PIPE_REJECT_REMOTE_CLIENTS`,
  `FILE_FLAG_FIRST_PIPE_INSTANCE`, identification-level impersonation only, 64 KiB request cap.
- Every service PenDevo configures listens on 127.0.0.1 only (bind settings written after the
  override files); MySQL X protocol off; pg_hba loopback only; Redis protected mode.
- Share routing: Cloudflare routes by Host, named tunnels use exact hostnames with a 404 catch-all,
  public hostnames are validated, tunnels die with PenDevo.
- Names (project, instance, domain, database) are validated in core, so the CLI cannot bypass it;
  SQL PenDevo builds uses checked names and proper quoting; passwords reach child processes through
  environment variables or temp files, never the command line; Copy diagnostics leaves secrets out.
- Downloads: HTTPS on every redirect hop, certificate checks never off, proxy variables ignored,
  timeouts; SHA-256 checked before anything is unpacked or run; zip and tar extraction cannot leave
  the target folder; symlinks skipped.
- Self-update: only strictly newer versions (no downgrade), the manifest's name, size and repo are
  cross-checked, only the two exes are taken, swap and rollback are safe.
- The CA: P-256, path length 0, key DPAPI-protected, installed in the current user's Root store
  without elevation; Remove and Renew clean up; the key never reaches the snapshot, diagnostics,
  pipe or logs. All `unsafe` code read (registry, files, pipes, cert store, desktop, DPAPI) has
  correct buffer lengths, NUL endings and handle ownership.

## Self-update hardening (no signing key on the owner's PC)

1. **Now, GitHub settings only:** turn on immutable releases (a published release cannot be
   changed); a tag ruleset for `v*`; run the release job in an environment that needs the owner's
   approval, with no bypass; keep the token on the owner's PC narrow (no Administration,
   Actions-write, Deployments or Workflows permission).
2. **Next, about 100-150 lines:** CI signs the manifest with an Ed25519 key kept only in that
   protected environment; PenDevo checks the signature with `ring` (already a dependency) against
   a public key compiled into the exe. Blocks any release asset not made by the approved job;
   depends on M8 being fixed.
3. **Later, optional:** check GitHub artifact attestations, pinned to `release.yml`. Similar
   protection without a secret to steal, but needs a Sigstore verifier in Rust (large).
   Authenticode signing mainly helps SmartScreen on first installs.

## Not checked

- Live runs of M3, M5 and the M2 race (no Process Monitor run either); PostgreSQL and MariaDB
  were not running.
- Browser enforcement of name constraints, and whether Firefox uses a current-user root.
- The repo's real GitHub settings; release-note rendering in the UI; `tray_icon.rs` and
  `network.rs` beyond a skim.
