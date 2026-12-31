# Design changes after the last spec update

The changes below came after the last update of the spec (`docs/pendevo-mvp-spec.md`). Where they differ from the spec, **follow this file**. The matching screens are in `design/screens/` (1.2, 1.2b, 1.7, 3.2, 3.3, 3.3b).

## A. Duplicate a project with another version (1.2, 1.2b, 1.7)

1. **The project's "···" menu** has a new item "Duplicate with another version…", after "Project settings…", with the hint "same folder". Each menu item is 25px tall. The menu is clamped to the window and opens upwards when the row is near the bottom (1.2b).
2. **Dialog 1.7:**
   - Source box (the original project).
   - Name (default `<name>-<version>`, for example `shop-api-8416`).
   - Domain.
   - PHP (or Node) version select and Web server select.
   - Read-only Folder with a "same folder" chip: the duplicate shares the source folder.
3. **On start commands** of the duplicate are unticked by default, each with its reason. For example: `composer install` would overwrite the shared `vendor`.
4. **Ports** are assigned anew (for example :8086 / :9106). Button "Create duplicate".

## B. Component versions

1. **Each folder in bin is a separate build.** A project pins the **build's id** (see D), not a version number. Several builds of one line (8.4.15, 8.4.16), and even two builds of the exact same version (two 8.4.15 folders), can be installed side by side and run at the same time.
2. **Xdebug is stored per version line** (8.4, 8.3) and shared by every patch build of that line.
3. **A newer build never upgrades a project by itself.** New builds only show in Install component. The user changes the version on the project page, or uses Duplicate to compare.
4. **Catalog sources:**
   - PHP: windows.php.net releases + archives.
   - Node: `index.json` (with SHA-256).
   - Nginx: nginx.org. MySQL: the MySQL archives.
   - Apache Lounge: the current build only.
   - GitHub Releases for Mailpit/Bun.

## C. Components screen (3.2)

1. **Only installed builds are listed.** The screen no longer has per-row Install buttons or "is available" rows.
2. **Layout:**
   - Component tabs on the left with counts. A tab with a broken build gets a red badge.
   - Search box "Find a component or version, e.g. php 8.4 or 24.11".
   - A table grouped by version line (PHP 8.5, PHP 8.4…), as in Install component. Columns: Version | Build | Used by | Size | actions.
3. **The header** has only "Check for new versions" and "+ Install component".
4. **Next to the search box:**
   - Button "Open bin\<component>": opens Explorer; the name follows the selected tab.
   - Button "Rescan".
5. **Hint line under the search box:** copy an extracted build into `bin\<component>`, then press Rescan. Copy only the component's folder (for example `xampp\php`), not all of xampp.
6. **Each row has:**
   - The real folder name (mono, small, muted) under the version.
   - A button that opens the folder.
   - A Remove button that deletes that build's folder. It is disabled, with a tooltip naming the users, while a project, instance or the Web proxy uses it.
   - Xdebug rows indented under their version row.
7. **A "NEEDS ATTENTION · n" group** at the top of the list gathers broken builds (see E).

## D. No Add from folder: the bin folder instead

1. **The Add from folder screen** (old 3.5) and its button are removed. The user copies an extracted build into `<data>\bin\<component>\` by hand.
2. **Folder names stay as downloaded**, for example:
   - `bin\php\php-8.5.12-nts-Win32-vs17-x64`
   - `bin\node\node-v24.11.1-win-x64`
   - `bin\mysql\mysql-8.4.7-winx64`

   Install component extracts to these same names. The app never renames or deletes a user's folder by itself.
3. **Each build has a `pendevo.json` file** in its folder:
   - Contents: `id` (random, written once on first recognition), component, version, build (nts/ts), arch (x64/x86), toolset (vs17/vc15/VC11), source (install/hand), version_source (run/pe/name), checksum (if any), added_at.
   - The manifest is the source of truth. The folder name is only a guess when there is no manifest.
   - The app keeps `id → path` in its data. When the user renames a folder, the next scan finds it again by id and projects keep working.
4. **Projects pin the build's id.** When that build is missing or broken, the project row says "PHP 8.4.15 missing" with Install or Reinstall, and it cannot Start.
5. **Two builds of the same version are two builds, never merged:**
   - Components screen: both sit in the same version group (for example PHP 8.4), each row with its own folder name, Used by and Remove.
   - Version selects (project page, New project, Duplicate project): when two builds share a version, the folder name is added, for example `8.4.15 · php84-custom-pecl`. Otherwise just `8.4.15`.
   - php-cgi pools are split by **build id**, not by version. Two 8.4.15 builds run two pools on separate ports and can run at the same time.
   - Xdebug is still stored per line (8.4) and shared.

## E. Scanning the bin folder

The scan runs when the app starts, when the Components screen opens and on Rescan.

- **With a manifest:** only the manifest is read; no exe is run. The main exe must still exist.
- **No manifest but a main exe** (php-cgi.exe, node.exe, mysqld.exe, nginx.exe, httpd.exe, redis-server.exe, bun.exe, mailpit.exe, composer.phar): the version is recognised as in F. When it is recognised, the manifest is written with `source: "hand"` and an "added by hand" chip shows; the user does not have to press anything.
- **An exe that cannot run:**
  - A missing DLL is turned into the runtime to install: msvcr90 → Visual C++ 2008; msvcr110 → 2012; msvcr120 → 2013; vcruntime140 → 2015–2022, with x86 or x64.
  - Shows "Can't run: needs VC++ 2012 x86 · Get it". The link opens Microsoft's download page. PenDevo never installs runtimes itself.
- **No main exe:** shows "Not recognised" with only an open-folder button.
- **Two folders with the same id** (a folder that already had a manifest was copied): the folder at the recorded path keeps the id. The other one gets a new id and `source: "hand"`, and its manifest is rewritten.
- **Same version is not an error:** both show normally (see D.5).
- **Leftover `.tmp-*` folders** from an interrupted install are cleaned up on start.
- **Recognition runs again** only on Rescan and only for folders that changed (different mtime, or the main exe changed size).

## F. Recognising the version of a folder without a manifest

The app tries three ways in order and moves to the next when one gives no answer.

**a. Run the version command**
- Runs hidden, limited to 5 seconds, inside a Job Object so a hang can be killed. The working folder is a temporary folder.
- Reads both stdout and stderr.

| Component | Command | How the output is read |
|---|---|---|
| PHP | `php -n -v` | Version, NTS/TS, toolset (Visual C++ 2022 → vs17), x64/x86 |
| Apache | `httpd -v` | The line `Apache/<ver> (Win64\|Win32)` |
| Nginx | `nginx -v` | Written to stderr: `nginx/<ver>` |
| MySQL | `mysqld --version` | `Ver <ver>` and `Win64`. When the text has `MariaDB`: "Not recognised: MariaDB isn't supported yet" |
| Redis | `redis-server --version` | `v=<ver>` and `bits=64\|32` |
| Node.js | `node -v`, `node -p process.arch` | |
| Bun | `bun --version` | |
| Mailpit | `mailpit version` | |
| Composer | `<php> composer.phar --version` | `<php>` is any registered PHP build. Without one, go to c |

**b. Read the files without running them**
- The architecture comes from the Machine field of the PE header: `0x8664` is x64, `0x14c` is x86. This field is always read to cross-check the command's result.
- The version comes from VERSIONINFO (FileVersion/ProductVersion) of: `php8.dll`/`php8ts.dll` (or `php7*.dll`, `php5*.dll`), `httpd.exe`, `node.exe`, `php_xdebug.dll`. The `pelite` crate can be used.
- Used when the exe cannot run (for example a missing VC++ runtime). The right version still shows, with the "Can't run" state.

**c. Guess from the folder or file name**
- A regex per component, for example:
  - `php-(\d+\.\d+\.\d+)-(nts|ts)?-?Win32-(vc\d+|vs\d+)-(x64|x86)`
  - `node-v(\d+\.\d+\.\d+)-win-(x64|x86)`
  - `mysql-(\d+\.\d+\.\d+)-winx64`
  - `nginx-(\d+\.\d+\.\d+)`
  - `php_xdebug-(\d+\.\d+\.\d+)-(\d+\.\d+)-`
- For Composer: look for the literal `VERSION` constant in `composer.phar`.
- A name-based result is used only when a and b both fail. Then `"version_source": "name"` is written to the manifest.

**Handling the result**
- **All three fail:** shows a "Version unknown" row with an open-folder button. No version can be typed by hand and no project can pin this build.
- **a gives a different version than the folder name:** trust a. Show a small note "Folder name says <x>"; the folder is not renamed.

## G. Install component (3.3, 3.3b)

1. **Dialog:**
   - Component tabs on the left.
   - A version search box. Every release is listed (no "Show older versions" switch; design updates AD.5).
   - The list is grouped by version line. Installed builds show an "Installed" chip and cannot be selected.
2. **Versions already in bin** (hand-copied ones too) show "Installed" and cannot be selected, since a new download would clash with the folder name. For a second build of the same version, the user copies the folder by hand.
3. **The dialog footer** shows the full target path, for example "Goes to bin\php\php-8.5.12-nts-Win32-vs17-x64; no project changes."
4. **Install order:**
   1. Download and check the checksum.
   2. Extract into `.tmp-*`.
   3. Test-run the exe.
   4. Write the manifest (with a new id).
   5. Rename the temporary folder to the real name.
5. **Checksums** (replacing the spec's "SHA-256 only" rule):
   - SHA-256 when the source publishes it.
   - PHP archives only have `sha1sum.txt`: check SHA-1 and show an amber "Checksum" box explaining it. Then run `php -n -v` to confirm the version.
6. **Architecture exceptions** (replacing the "x64 only" rule):
   - PHP 5.5 and 5.6: x86 by default, noted "recommended for 5.x". The x64 build is still listed, marked "experimental x64 build".
   - PHP 5.4 and older: x86 only.
7. **Old builds** show an amber "Old build: check before you install" box (3.3b) when the build needs a Visual C++ runtime this machine does not have, is an x86 build, or is a PHP line past its end of life (roadmap 23.7a: this replaces "PHP < 7.4, Node < 16"; the version alone decides nothing):
   - The VC++ runtime needed and that it was not found, with an "Open Microsoft download page" button.
   - "Only SHA-1 is published" when the source has only SHA-1.
   - Known limits: x86 uses 32-bit integers and no files over 2 GB; "No security fixes since {year}" for a PHP line past its end of life. There is no Node 10 corepack line.
   - A build with none of these but without SHA-256 shows only the small "Checksum" box.
8. **An "Install the CA bundle too" option** (on by default) so cURL and HTTPS work in PHP.

## H. Old Node and the DNS preload file

The preload file `pendevo-dns.cjs` must check that `dns.promises` exists before wrapping it. Node 10 has it only from 10.6, and still experimental there. Always load the preload with `--require`, never `--import`.

Reading `dns.promises` prints "ExperimentalWarning: The dns.promises API is experimental" into the project's log on Node 10.6 to 11.13, so the preload wraps it only from Node 11.14 on (from `process.versions.node`); older Node keeps only the `dns.lookup` wrapper (roadmap 28.1).

## I. Domain field and the domain suffix

1. **One suffix for the whole app.** The domain suffix is set only in Settings › Web proxy. Changing it moves every project to the new suffix (the "Change the domain suffix" dialog). There is no per-project suffix.
2. **The Domain field takes only the name**, in New project, Duplicate and the project's General tab. The suffix (`.localhost` or the one set in Settings) is shown beside the field as fixed text and cannot be edited there. A typed suffix is not added twice.
3. **Node dev servers on another suffix.** Vite (also inside Nuxt), Next.js and Nuxt answer only `localhost` and `*.localhost` by default. When a project's names use another suffix:
   - Node and Bun project processes get `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS` with the project's domain and aliases that do not end in `.localhost`. The project's own environment variables can override it.
   - The proxy route has an extra `location` for `/_next`, `/__nextjs` and `/__nuxt_dev__` that sends the `.localhost` twin as the `Host`, and as the `Origin` when the page was opened on one of the project's own names (`http://shop.test` → `http://shop.localhost`). Other origins pass unchanged, so Next.js still blocks other websites.
   - No project file (`next.config`, `vite.config`, `nuxt.config`) is changed.

## J. Database versions

1. **MySQL 5.7 is in the catalog** next to 8.4 and 8.0, for old projects. It is 5.7.44, the last 5.7 release, marked end of life. It works like the other versions, with one difference in the generated `my.ini`: 5.7 has no X Plugin and stops at an unknown `mysqlx` option, so `mysqlx=OFF` is written only for MySQL 8 and later. A 5.7 data folder stays on 5.7: moving to 8.0 means a new instance and an import, as for any series change.

2. **MariaDB is a database engine** next to MySQL and Redis (the spec listed it as out of scope; screen 2.2 showed it as "MariaDB · later"). The catalog has the LTS releases from 10.6 on: 12.3.4, 11.8.10, 11.4.14, 10.11.20 and 10.6.28 (10.6 marked end of life), downloaded from mariadb.org and checked against the SHA-256 that mariadb.org publishes. Builds live in `bin\mariadb` and get their own Components tab; a MariaDB build found in `bin\mysql` is shown as not recognised, with a hint to move it. In 2.2 the MariaDB segment is enabled and shares the MySQL note; on the Databases screen MariaDB instances get their own MARIADB group. An instance runs like a MySQL one (same `my.ini` template, `pendevo_admin`, root password, backups, imports, HeidiSQL, connection strings with `mysql://`), with these differences:
   - The data folder is created with `mariadb-install-db`, and the `my.ini` it writes into the data folder is deleted.
   - The first-start init file also drops the extra passwordless root accounts (127.0.0.1, ::1 and the computer name) and the `test` database, so only `root@localhost` is left.
   - No `mysqlx` line in `my.ini`, and the database list skips `information_schema_stats_expiry`.
   - The tools are `mariadbd`, `mariadb`, `mariadb-dump` and `mariadb-admin`; the client is run with `--skip-ssl-verify-server-cert` so 11.4 and later print no certificate warning.
   - An instance cannot switch between MySQL and MariaDB versions; moving means a new instance and an import.

## K. PHP versions

1. **PHP 7.1, 7.2 and 7.3 are in the catalog** next to 7.4 and 8.x, for old projects: 7.1.33 (VC14), 7.2.34 and 7.3.33 (VC15), the last NTS x64 build of each series, all marked end of life. They come from the windows.php.net archives, which publish no SHA-256 for them, so the hash in the catalog is the one PenDevo computed (as for MySQL 5.7). They need the same VC++ 2015-2022 runtime as 7.4 to 8.3.
2. **Xdebug works on PHP 7.1 to 8.0 too.** Their DLLs are listed only on xdebug.org/download/historical, and older names put the compiler before `nts` (`php_xdebug-3.1.6-7.4-vc15-nts-x86_64.dll`); both pages and both name styles are read, with a built-in fallback for every series from 7.1. PHP 7.2 to 7.4 get Xdebug 3.1.6. PHP 7.1 only has Xdebug 2 (2.9.8), so its `php.ini` uses the Xdebug 2 names (`xdebug.remote_enable`, `xdebug.remote_autostart`, `xdebug.remote_host`, `xdebug.remote_port`) set to behave like the Xdebug 3 lines: debug every request, connect to 127.0.0.1:9003.
3. **A project with Xdebug on gets the DLL when its PHP build has none**: after Save moves it to another PHP version, and when it starts (the DLL may have been removed in Components). The download runs as a task; once it is done, a running project restarts so its `php.ini` loads Xdebug. Before that, the project runs without Xdebug. If the download fails, the toast says the project runs without Xdebug and that the next start tries again; the saved settings (new PHP version, switch on) are kept.
4. **Downloads started by a button show on that button.** While the Xdebug DLL downloads, the PHP tab shows a spinner in place of the switch, "Xdebug · downloading…" and the PHP version with the percentage; the switch cannot be clicked. The first Adminer click downloads Adminer: the Adminer button is greyed out and a line under the connection row, at the right below the buttons, shows a spinner, "Downloading Adminer · 60%" and Cancel (Cancelling… once clicked), so the connection address keeps its full width (design screen 2.1x, added in the milestone 26 follow-ups). Preview screen `1.3x` shows the Xdebug download (not a design screen).
5. **Adminer has a Components tab.** Adminer is the last tab of Components and of Install component, so its builds can be seen, installed and removed like the others. Used by says "Adminer (open now)" for the Adminer build that runs and for the PHP build it runs on, "opens from Databases" for the newest build and "not used · only the newest opens" for older ones. Adminer running does not grey out Remove: removing that build stops Adminer first (hover says so), and the next Adminer click starts it again. In Databases the button reads "Adminer ↓" while no Adminer is installed; its hover says the first click downloads it (about 0.5 MB) and opens it. HeidiSQL stays as it was. Preview screens `3.2a` and `2.1y` show the tab and the button (not design screens). To update Adminer: Check for new versions, then install the new version from the Adminer tab; the next Adminer click stops an Adminer that still runs on an older Adminer or PHP build and starts it on the newest.
6. **No "Show older versions" switch in Install component.** PenDevo keeps no archive listing (older builds are copied in by hand and found by Rescan), so the switch had nothing to show. The search box takes the whole line and every release in the catalog is listed; this replaces the switch of design updates C and D and of screens 3.3 and 3.3b. *Replaced by section AB (milestone 28): the switch is back for the older builds whose source publishes a hash. Removed again by AD.5 (roadmap 28.3b).*
7. **Reset password and Root password have one password field, no choice cards.** The "Generate a new password" and "Set my own password" cards are gone: the field starts with a generated password, New makes another and the user can type over it. A grey line under the field says so; for root it adds "or leave it empty for no password". The Recover root box shows only in Root password, not in Reset password for a user. This replaces the cards of screen 2.6. Preview screen `2.6r` shows Root password (not a design screen).
8. **x86 PHP builds get the 32-bit Xdebug DLL.** The DLL follows the `arch` in the PHP build's `pendevo.json`: x64 names end in `-x86_64.dll`, x86 names do not (`php_xdebug-3.1.6-7.4-vc15-nts.dll`). xdebug.org made 32-bit DLLs only up to Xdebug 3.1.6, so x86 PHP 7.1 to 8.1 get one and x86 PHP 8.2 and newer do not ("There is no Xdebug build for PHP 8.4 x86 on xdebug.org."). A DLL for the other processor left in `ext` is ignored.

## L. Config of each database instance (2.1, 2.8, 2.8b, 4.1)

1. **Each MySQL, MariaDB and Redis instance has its own config**, saved with the instance in `instances.json`. MySQL and MariaDB: `innodb_buffer_pool_size` (128M), `max_allowed_packet` (64M), `max_connections` (151) and `sql_mode` (empty: the server default). Redis: `maxmemory` (0, no limit), `maxmemory-policy` (noeviction), Persistence (RDB snapshots, append-only file, or off) and Password (none).
2. **Instance config dialog (2.8, 2.8b)**, opened from a new **Config** button on the instance header (2.1), between Root password and Log; it is greyed out while the instance starts or stops. Each field shows "default …" or a "changed" chip with Reset. The Redis password has New and Copy. A box names the override file with an **Open my.override.ini** (or **Open redis.override.conf**) button. The footer says "Saving restarts this instance." with Cancel and **Save and restart** when the instance runs, "Used on the next start." and **Save** when it is stopped. A bad value shows in red in the footer and greys out the button.
3. **One override file per instance**: `<data>\etc\instances\<instance>\my.override.ini` or `redis.override.conf`, for every other option. PenDevo creates it once with a comment that says what it is for and lists the options PenDevo keeps, and never changes it. The generated `my.ini` and `redis.conf` read it after the dialog's fields and before the options PenDevo keeps (`basedir`, `datadir`, `port`, `bind-address`, `log-error`, `pid-file`; for Redis `bind`, `port`, `dir`, `logfile`, `daemonize`, `requirepass`), so an override wins over the fields but cannot move the port, the data or the logs. An option the server does not know stops the start; MySQL and MariaDB name it in `mysql-error.log`, Redis in `redis.log`.
4. **Redis password.** Stored encrypted like MySQL passwords. The graceful stop passes it to `redis-cli` in `REDISCLI_AUTH`, never on a command line, so Redis still saves before it exits. The connection string becomes `redis://:<password>@127.0.0.1:<port>` (masked until copied), and the Keys card shows a Password row with Copy.
5. **Settings (4.1) loses the Database instances card**; Network and logs takes the whole last row. "Start instances when PenDevo opens" was already a checkbox on each instance, and a drop always backs up first, so those two settings went too. On the first start after the update, a non-default `innodb_buffer_pool_size` or `sql_mode` from the old card is copied into every MySQL and MariaDB instance, then removed from `settings.json`.

## M. Local HTTPS (4.1, roadmap milestone 12)

1. **Settings › Web proxy and port ranges gains a Local HTTPS part** under the port fields: a
   state line, the HTTPS port (443) and **Set up HTTPS** / **Remove**. Off: "Off. Set up HTTPS
   makes a PenDevo CA for this data folder and asks Windows to trust it; projects then open at
   https:// too." (grey). On: "On: projects open at https://<name>.<suffix>/ and still answer on
   http://." (green). CA made but not trusted by Windows (the user said No in the Windows
   dialog, closed PenDevo while Windows asked, or removed it by hand): a red line, and Set up
   HTTPS asks Windows again; until then the proxy serves no HTTPS and links stay http://. While
   Windows' dialog is open the buttons are greyed out and a grey line says so. Preview screen
   `https` shows the On state (not a design screen).
2. **HTTP keeps working**; there is no redirect to HTTPS (owner, 2026-12-02). Apps that need
   HTTPS redirect themselves.
3. **Open, Open in browser and Copy URL use `https://` while HTTPS is on**, with the port only
   when it is not 443 (or 80 for HTTP). The default page of the proxy links to `https://` too.
4. **Files**: the CA in `<data>\certs` (`ca.pem`, `ca.json` with the key encrypted by
   DPAPI); project certificates in `<data>\proxy\certs` (`<project>.pem`, `.key`, `.json`,
   and `_default` for the proxy's default server); PHP's CA file
   `<data>\certs\cacert-with-pendevo.pem`. Remove deletes all of them.
5. **The HTTPS port must differ from the Web proxy port**; Save says so otherwise. Set up refuses
   when another program holds the HTTPS port.
6. **New WordPress projects follow the address they are opened on.** The WordPress template adds
   `WP_HOME` and `WP_SITEURL` built from the request's host and scheme to the custom settings
   of `wp-config-sample.php`; WordPress's installer copies them into `wp-config.php`. A new
   domain suffix, HTTPS or a shared URL then never redirects back to the old address. Links
   already saved in posts keep the old address.
7. **Older WordPress projects are offered the same settings when their domain moves.** PenDevo
   reads each project's `wp-config.php` (in the web root or one folder up). When it has no
   `WP_HOME`, the Change the domain suffix confirmation names those projects and shows a ticked
   checkbox "Add the site address settings to their wp-config.php", with a grey note that each
   file is copied first and which files are read-only. The Domain field of such a project shows
   the same checkbox while the domain is changed. The copy goes to
   `<data>\backups\wordpress\<project>\` and is deleted once the change is written and read
   back; a read-only file is made writable for the change and read-only again after; a failed
   change puts the file back, keeps the copy and shows an error. Preview screen `suffix` shows
   two such projects (900 points tall).

## N. PostgreSQL (2.1p, 2.2, 2.8c, 3.2, 3.3, 4.1; roadmap milestone 13)

1. **PostgreSQL is a database engine** next to MySQL, MariaDB and Redis (the spec listed it as out of scope; screen 2.2 showed "PostgreSQL · later"). The catalog has the newest release of series 18, 17, 16, 15 and 14 (14 marked end of life), as EDB's Windows x64 binary zips from `get.enterprisedb.com`. EDB publishes no checksum for them, so the SHA-256 in the catalog was computed by PenDevo from the downloaded zips. The zips also hold pgAdmin 4, StackBuilder and the HTML docs (about 1 GB unpacked); those folders are left out of the install, so a build takes 130 to 165 MB. Builds live in `bin\postgresql` with their own Components tab (3.2) and Install component group (3.3, grouped by major version). Screens 3.2 and 3.3 also show the MariaDB and Adminer tabs that the design files lack.
2. **Add instance (2.2)** enables the PostgreSQL segment, with its own note: the first start creates the data folder with the superuser `postgres`, which needs no password from this PC. The suggested name is `postgresql-<major>`; ports start at 5433 (a new PostgreSQL field in Settings › Web proxy and port ranges, 4.1, where the MySQL field is now labelled "MySQL and MariaDB" and Mailpit moves to the next row). An instance cannot move to another major version once its data folder exists.
3. **How an instance runs.** The first start runs `initdb` with `postgres`, UTF8 and the C locale. `postgres.exe` runs under the supervisor with PenDevo's own `postgresql.conf` and `pg_hba.conf` in `<data>\etc\instances\<instance>\`; port and `listen_addresses = 127.0.0.1` are also given on the command line, so neither the override nor `ALTER SYSTEM` can move them. `pg_hba.conf` lets `postgres` in without a password from 127.0.0.1 and ::1 and every other user with its password (scram-sha-256). It counts as running once `pg_isready` answers; Stop runs `pg_ctl stop -m fast` and waits up to 30 s. The server log is `<data>\logs\instances\<instance>\postgresql.log`. PostgreSQL refuses to run with administrator rights; when PenDevo was started as administrator the start fails with a message that says to open PenDevo again without "Run as administrator".
4. **Databases screen (2.1p).** PostgreSQL instances get a POSTGRESQL group. There is no Root password button. The Users card starts with `postgres` ("superuser · no password from this PC", "Used by PenDevo too") and has no `pendevo_admin` row. A user with "All databases" is not a superuser (roadmap 34.8; one made a superuser before changes at the next start of the instance): it may create databases, reads and writes every table, view and sequence (`pg_read_all_data`, `pg_write_all_data`), and gets all privileges on each database and its `public` schema, also on databases created later (at once when PenDevo creates them, otherwise at the next start). Tables stay owned by the user that created them, so altering or dropping another user's table fails with PostgreSQL's "must be owner of table"; a user with a list of databases gets all privileges on each and on its `public` schema. Deleting a user first gives what it owns to `postgres` in every database. Create database (2.3) has no character set and collation on PostgreSQL: a line says every database uses UTF8 and the C locale. Database and user names follow PostgreSQL's limits (63 characters; `postgres`, `template0`, `template1`, `public` and names starting with `pg_` are refused).
5. **Backups and imports.** A backup is a plain `pg_dump` without owners and grants, gzipped like a MySQL backup. An import streams the file into `psql` and stops at the first error. It runs as the first user with access to the target database, so that user owns the imported tables; lines that create or switch databases (`CREATE DATABASE`, `ALTER DATABASE`, `\connect`) and lines that set owners or grants are skipped, and the success message says how many. Drop all tables first drops and recreates the database and gives its users their access back.
6. **Config (2.8c).** Four fields: `shared_buffers` (128MB), `work_mem` (4MB), `max_connections` (100) and `log_min_duration_statement` (-1, off). Sizes take kB, MB, GB or TB. Every other option goes in `postgresql.override.conf`, read after the fields and before the options PenDevo keeps (`data_directory`, `hba_file`, `ident_file`, `port`, `listen_addresses`, logging to stderr).
7. **Connection box.** `postgresql://user:password@127.0.0.1:<port>/<database>`, and Copy .env writes `DB_CONNECTION=pgsql`. Adminer is now the build with every driver (MySQL and PostgreSQL), and its `php.ini` loads `pgsql`; the MySQL-only Adminer that earlier versions installed is replaced the first time Adminer is opened for a PostgreSQL instance. HeidiSQL opens PostgreSQL instances too (network type 8).

## O. Sharing a project on the internet (1.1i, 1.1r, 1.1s, 1.2, 1.2b, 1.3n, 1.8, 1.8b, 4.1; roadmap milestone 14, 36.14, 36.15, 36.18, 36.19)

1. **Share on the internet…** is in the project ··· menu (row and project page), after View logs, with the hint "Cloudflare". It reads **Stop sharing** while the project is shared. A running project also has a share button in its row and in the project page header (item 10).
2. **Share project (1.8, 1.8b)** always opens with the amber "Public on the internet" warning; there is no "don't ask again". The address is either:
   - **Quick link**: a random `https://….trycloudflare.com` address from a Cloudflare quick tunnel, no account, new on every share;
   - **Your domain**: a hostname on the domain picked when Cloudflare was connected, `<project>.<domain>` by default, editable, and remembered per project. Disabled with an "Open Settings" link while Cloudflare is not connected.
   Share is disabled until the project runs and cloudflared is installed; an amber box says which is missing, with an **Install cloudflared** button that opens Install component on the cloudflared tab.
3. **Hints in the dialog**: a Laravel project with Vite's `public/hot` file gets "visitors get no CSS or JS; run `npm run build` and stop Vite"; a WordPress project whose address is in the database (M.7) gets the same offer as Change the domain suffix: **Add the site address settings**.
4. **A shared project (1.1i)** has a blue **Shared** tag after its name (**Sharing…** while the tunnel starts), and its open row has a blue bar: "Shared at `<address>` · anyone with the link can open it" with **Copy link**, **Open** and **Stop sharing**.
5. **How a share reaches the project.** cloudflared sends each request to the Web proxy's HTTP port with the visitor's `Host`. The proxy has a route per public hostname (`<project>.share.conf`) that sends `X-Forwarded-Proto: https`, so PHP sees `HTTPS=on` and the public host; Node dev servers get the `.localhost` name as `Host` and `Origin`. The Web proxy must run, so sharing asks to start it first.
6. **A share ends** with Stop sharing, when the project stops, and when PenDevo closes. It is not restored after a restart. A tunnel that ends by itself says so in a notice.
7. **Settings › Sharing (4.1)**, a card under Network and logs:
   - **Connect Cloudflare** runs `cloudflared tunnel login` and opens the login page; the user picks a domain. PenDevo then creates one tunnel `pendevo-<computer>` and keeps its certificate, credentials and config in `<data>\cloudflared\`. While it waits: **Open the login page** and **Cancel**. Connect runs as a task: after the login the line names its step ("Creating the tunnel…", "Reading the domain…"), Cancel turns into a greyed **Cancelling…** until it has stopped, and closing PenDevo cancels it and waits for it. A cancelled Connect ends without a toast; when it had already created the tunnel, it deletes that tunnel and the files it wrote, and only a tunnel it cannot delete is named in a warning.
   - Connected: "Connected: tunnel `pendevo-<computer>` on `<domain>`" and **Disconnect**. When Cloudflare does not say which domain was picked, a Domain field asks for it.
   - Each hostname shared on the domain gets a DNS record (CNAME) to the tunnel. A hostname that already has a record pointing elsewhere is refused, never overwritten.
   - **Disconnect** stops the shares on the domain and deletes the tunnel. Cloudflare keeps the DNS records; the notice names them so the user can delete them in the dashboard.
   - When cloudflared is not installed, the card shows **Install cloudflared** instead.
8. **The QR code of a share link (1.1r; roadmap 36.14).** The blue bar gets no new button. **Copy link** copies the address as before and also opens a popup under the button (the popup frame: white, 1 pt `control` border, radius 8, 14 pt padding, 242 pt wide; it flips above when there is no room below): "Link copied" (13 px SemiBold) after a green (`ok`) check circle, then the QR code of the live public address, the address under it (12 px mono, centred, broken anywhere when longer than a line) and "Or scan it with your phone's camera" (12 px, `muted`). The code is made in the app (no image, no network), dark (`ink`) modules on white with a 4-module quiet zone in a square with a 1 pt `line` border and radius 6, about 180 pt: each module is a whole number of pixels, so the square is 160 to 200 pt depending on the address and the screen scale. The button keeps its label and there is no toast: the popup is the confirmation. It closes on a click outside, Esc, or when the share ends or its address changes. Both kinds of share (quick link and own domain) work the same. Screen 1.1r is 1.1i in a 1100×840 window, so the popup fits under its button.
9. **A share is working only once its link reaches the project (1.1s; roadmap 36.15).** After the address appears the share stays **Sharing…** and the bar reads "Checking that `<address>` opens the project…" with Stop sharing, while PenDevo opens the address itself every 2 s for up to 90 s (its own DNS over HTTPS lookup at Cloudflare, never Windows' DNS). Only an answer with the share route's `X-PenDevo-Share: <project>` header counts, whatever its status. When it answers: the success toast as before and the live bar of item 4. When it does not: the share is kept, a warning toast says so, the tag turns amber **Not reachable yet** (`warn_box` fill, `warn_text` 11 px), and the blue bar says why in one line: "**Not reachable yet.**" (12 px SemiBold, `warn_text`) and the reason (12 px, `primary_dark`): "Cloudflare is not ready for this link." (an answer without the header: 530, 1033, 502), "Its name is not found on the internet." (Cloudflare's DNS does not know it) or "Nothing answers at this link."; on the right **Copy link** (with its QR popup, item 8), **Check again**, **New link** (quick links only: stops the tunnel and starts a new quick tunnel) and **Stop sharing**. Under them, at the bar's width, the hint "If only your browser cannot open it, turn on Secure DNS (Cloudflare) in Chrome, or wait a few minutes." (12 px, `ink2`). While Check again runs, its button reads **Checking…** and is disabled with New link; the bar stays amber until the check ends. There is no Open button in this state.
10. **The project page shows a share like the Projects row (1.3n; roadmap 36.18).** A shared project's page shows the same blue bar as its open row (item 4, items 8 and 9: Shared at / Checking / Starting / Not reachable yet, with Copy link and its QR popup, Open, Check again, New link, Stop sharing), as its own band under the header, above the "No HTTP answer" band, at the page's 32 pt margins and 12 pt below; one function draws it in both places. The header gets the row's terminal icon button (same icon, tooltip and Open terminal command, 32 pt high) in every status, as in the row (AG.4; roadmap 36.19): right after the status's buttons, between Stop and Share when running (Open, Stop, terminal, Share) and at the right end otherwise (Start, terminal; Restart, terminal; Open, Stop, terminal while starting; Open, Stop…, terminal; Set start command, terminal for a project that is not set up). A project with a missing build shows Install and no icon. While a project is shared, its share button in the row and in the header keeps the blue outline but does nothing: no click, no hover or pressed fill, no hand cursor, tooltip "Shared · stop it with Stop sharing in the blue bar"; the header button reads **Shared**. A share is stopped with **Stop sharing** in the blue bar or in the ··· menu, which keeps its Stop sharing item.

- **Start when PenDevo opens in an open row.** The detail area of an open project row has a "Start when PenDevo opens" checkbox under the process chips. It saves at once (no Save button); it is the same setting as Behaviour › When PenDevo opens.
- **Share button next to Stop.** A running project has a share icon button next to Stop in its row, and a "Share" button in the project page header. It opens Share project; while the project is shared it is drawn blue (blue outline) and does nothing ("Shared" in the header): the share is stopped in the blue bar or the ··· menu (item O.10, roadmap 36.18).

## P. PHP extensions (1.3h; roadmap milestone 15)

- **Extensions card in the PHP tab**, under "Kept in step for you": a tick box for every
  `ext\php_<name>.dll` of the project's PHP build, four to a line, in name order. OPcache (always
  on) and Xdebug (its own switch) are not listed. Ticks are part of the tab's draft: they count
  as unsaved changes and Save restarts php-cgi. A project stores only what differs from the
  default (PenDevo's usual list on, every other extension off).
- **Missing extensions.** An extension the project turned on that the PHP build does not have
  (after a PHP switch) is named in an amber line under the grid, with **Turn off**;
  `php.ini` leaves it out. The tab follows the PHP version of the draft: a version picked in
  the Runtime tab shows its own extensions (and the title its version) before it is saved.
- **PECL extensions PHP does not ship**: redis, apcu and imagick, from a list pinned in PenDevo
  with a SHA-256 for each build (PHP 7.4 to 8.5). A row shows **Install · <size>** when the build
  lacks it, a disabled **Installing…** with the percentage while it downloads, and **Remove** once
  installed. Install only puts it into the build; the user ticks it in each project. Remove
  refuses while a running project has it loaded, and turns it off in the projects that had it on.
- The line under the settings table now says "Any other setting goes in this project's
  php.override.ini", since extensions have their own card.

## Q. Settings: Web proxy and domains, Port ranges (4.1)

- The old "Web proxy and port ranges" card is split in two, so the domain suffix sits next to
  what depends on it. **Web proxy and domains** (left): Web proxy port and Proxy Nginx, then
  Domain suffix with **DNS for .<suffix>** right under it (only for a suffix other than
  `.localhost`), then Local HTTPS. **Port ranges (first port tried)** (right, under PHP
  defaults): project web servers, Node apps, PHP FastCGI, MySQL and MariaDB, PostgreSQL, Redis
  and Mailpit. The left card and the right column share a height.

## R. Tray icon and closing to the tray (4.1; roadmap milestone 16)

- **Settings › General › When the window is closed**, under the restart tick box: Ask each
  time (the default), Keep running in the tray, Stop everything and quit. The hint under it
  says how to reach PenDevo in the tray.
- **Quit PenDevo?** (no design screen) gains **Keep running in tray** between Cancel and Stop
  all and quit, and a "Don't ask again (change it in Settings › General)" tick box that saves
  the button chosen as the setting. Both show only when the tray icon is there; without it the
  dialog is as before. With nothing running but the Web proxy, closing still quits at once.
- **Keep running in the tray** hides the window and its taskbar button. The first time in a
  session a Windows notification says PenDevo is still running.
- **The tray icon** is always there while PenDevo runs. Left click (or Enter) shows the window.
  The tooltip says how many projects run and how many crashed.
- **Right-click menu**: Open PenDevo (bold), Projects ▸ and Services ▸ (a submenu for each
  project and database instance, ticked when running, "· crashed" after a crashed one), Stop
  all projects (grey when none runs), Quit PenDevo. Quit from the tray shows the window and
  stops everything without asking.
- **While the window is hidden**, each new error notice (a crash) also shows a Windows
  notification; clicking it shows the window.
- **A second start** of PenDevo shows the running window, also when it is hidden in the tray.

## S. Terminal PATH (5.1, every screen's sidebar; roadmap milestone 21)

- **A new sidebar item, Terminal PATH**, between Components and Settings, on every screen.
- **Screen 5.1** lists eight rows: PHP, Composer, Node.js, Bun, MySQL or MariaDB (one row: both
  have `mysql`), PostgreSQL, Redis, cloudflared. Each row shows the commands it gives, a
  dropdown (None, or a usable installed build, newest first), and what a new terminal runs for
  its first command: a green **PenDevo** chip with the path, **Not from PenDevo:** with the
  path of another program, or "Not found in new terminals".
- **Nothing goes on PATH by itself.** Every row starts at None, also after Install the basics.
- **PenDevo adds `<data>\path` folders to the front of the user PATH once**, while at least one
  row is set, and takes them away when every row is None. Each row's folder is a directory
  junction to the chosen build, so switching a version does not edit PATH again. A grey line
  says that terminals and editors already open keep the old PATH.
- **Another program wins:**
  - On the system PATH: a red **System PATH wins** chip and a red box with **Remove from system
    PATH…**, which removes that folder after one UAC prompt (a `.reg` file imported with
    `reg.exe`). The box also says how to do it by hand in Windows › Edit the system environment
    variables.
  - On the user's own PATH, in front of PenDevo's folders: an amber **Another folder wins**
    chip and **Put PenDevo first** (no prompt).
- **PHP in terminals** reads a `php.ini` PenDevo writes next to the chosen `php.exe` (the
  default extensions, the CA bundle, no memory limit). A `php.ini` there that PenDevo did not
  write is left alone and the row says so. Projects never read it.
- **Composer** runs on the PHP row's build; the row says so when PHP is None. **Node.js**
  builds send `npm -g` packages to the version's own `global` folder, as in projects.
- **Removing a build** in Components takes it off the Terminal PATH first; a build that is
  gone at start is taken off with a notice.

## T. Builds are chosen by folder (3.2 and every build picker)

- **A build is its folder.** Two builds of the same version (8.4.15 from windows.php.net and a
  hand-made `php84-custom-pecl`) are told apart by their folder names, so the folder name is
  what the user reads and picks everywhere.
- **Components (3.2)** replaces the Version and Build columns (C.2, C.6) with one **Folder**
  column: the folder name on top (mono, dark), and the version and build below it in small grey
  text ("8.4.16 · NTS x64", "—" when the version is unknown). Used by, Size, the buttons, the
  chips and Needs attention stay as they were. Search still matches the version and the folder
  name.
- **Every dropdown that picks an installed build** shows folder names: Settings › New project
  defaults (PHP, Apache, Nginx, Node.js, Bun) and Web proxy › Proxy Nginx (4.1), New project
  (1.4, 1.4b), the Runtime tab (1.3b, 1.3c), Duplicate with another version (1.7), Add database
  instance (2.2) and Terminal PATH (5.1).
  - The closed dropdown shows the picked folder name, cut with "…" when it is too long; hover
    shows the whole name with its version and build.
  - The open list shows each folder name with "8.4.16 · NTS x64" in grey on a second, smaller
    line. A list that mixes components (web servers in 1.7, MySQL or MariaDB in 5.1) names the
    component too ("Apache 2.4.71 · x64"); notes such as "LTS" or "same as shop-api" are added
    to the grey line.
  - Words that are not builds stay as they were: "Newest" (with the newest folder name in grey),
    "None", "8.2.29 (download)" in New project.
  - Only usable builds are offered, as before.
- **What is saved is the build id**, so the exact folder is kept. New project defaults and the
  proxy's Nginx in Settings used to hold a version ("8.4.15"); such a version still works, and
  the next scan of `bin` rewrites it to the id of the build it resolves to, as for projects
  (D). A default whose build was removed falls back to the newest usable build (a version that
  is no longer installed but can be downloaded is still offered in New project).

## U. Installing components and the Web proxy at start (0.1, 0.1b, 0.1c, 1.1h, 3.3, 3.3b, 3.3c; roadmap milestone 25)

- **Nothing is chosen for the user.** Install component (3.3) opens with no release picked: the
  footer says "Pick a version to install." and has only Close. The notes, the "Goes to bin\…"
  line and the Install button show once a release is picked (3.3b).
- **Close, not Cancel, in 3.3.** The footer button only closes the dialog; an install that
  runs goes on, with its progress on the Components page. While the picked release installs, a
  grey box under the list shows the step, the file, the percent, a bar and a **Cancel** link
  that stops the whole install (3.3c); the Install button is greyed out meanwhile.
- **Install component grows with the window (3.3, 3.3b, 3.3c; 2026-12-03).** The dialog keeps
  20 px above and below it, so it is 600 px tall at the smallest window (as before) and grows
  with a taller window up to 900 px. The version list takes the height left in the right
  column above what sits under it (the CA bundle checkbox, the old-build notes, the install
  progress) and scrolls only when its rows need more; with fewer rows the box shrinks to fit
  them. It never gets shorter than 230 px of rows; below that the dialog's body scrolls.
- **Install the basics (1.1h)** offers PHP, Node.js and MySQL with nothing ticked; the intro
  says "Tick what you need". With nothing ticked the footer says "Nothing ticked yet" and has
  only Choose versions…; ticking shows "N components · about X MB" and Install N components.
  Nginx is no longer a row: it is installed first, by 0.1. The box shows while there are no
  projects and nothing but Nginx and the CA bundle is installed. The Services strip shows
  "Web proxy · :80" running, since the install from 0.1 starts the proxy.
- **Install the Web proxy (0.1)** opens over the Projects page (1.1h dimmed behind it) whenever
  PenDevo starts, or runs, with no Nginx build the Web proxy can run on. It has no ✕ and Esc does nothing. It names the newest Nginx in
  the catalog, its size and the folder it goes to, with **Quit PenDevo** and **Install Nginx
  <version>**.
  - Downloading (0.1b): the row shows the step, the percent, a bar and Cancel; the primary
    button reads "Installing…" and is greyed out. Cancel goes back to 0.1. A failed install
    shows the error in a red box above the buttons and the primary button reads Retry.
  - Quit PenDevo (0.1c) asks once more: a red box says PenDevo cannot work without the Web
    proxy and closes now; **Go back** returns to 0.1, **Close PenDevo** closes the app (an
    install still running is cancelled first).
  - When the install is done the dialog closes and 1.1h shows, and the Web proxy starts at
    once (roadmap 26.9), whatever "Start when PenDevo opens" says. Only this install starts
    it: a Cancel, a failed install or closing PenDevo during the download starts nothing, and
    an Nginx install from Components never starts or restarts the proxy.
- **Cancel and Cancelling… on every background task (0.1b, 1.1h, 1.3, 1.3h, 1.4, 2.1, 2.7,
  3.2, 3.3c; milestone 26 follow-up).** Every task the core runs can be cancelled from where
  its progress shows: installs (0.1b, 1.1h, 3.3c, the Components download row, the Adminer
  button of 2.1), Check for new versions (a Cancel link beside "Checking…" on 3.2), a database
  Backup (a Cancel link beside "Backing up…" in its row), an Import (the dialog's Cancel button
  while it runs), New project while it creates (its Cancel button, greyed before, now stops
  the creation), the Xdebug download (a Cancel link under "Xdebug · downloading…") and a PECL
  install (a Cancel link beside "Installing…"). Clicking Cancel turns it at once into a greyed
  "Cancelling…" that cannot be clicked, until the task ends; then the view goes back as before
  (0.1b to 0.1, New project to its form with "Cancelled.", Import to its form with the
  cancelled progress). Closing Import with ✕ while it runs still cancels it and closes.
  Dropping the tables (Import with "Drop all tables") or the database (Drop after its backup)
  is the point of no return: during it the step reads "Dropping… cannot be cancelled" and
  no Cancel shows (in the Import dialog and in place of the Backup row's Cancel link).
  A cancelled New project deletes what PenDevo made for it in that create: its settings,
  generated config, logs and runtime files, and the project folder when that create made it
  (the folder did not exist when the create started). This is the one case where PenDevo
  deletes a code folder: a folder the user picked that already existed (Existing folder, an
  empty or non-empty folder for Blank PHP, an empty folder for another template) is never
  touched, and a failed create still leaves its files. No proxy route or database is made
  before the project is saved, so none is left to delete.
  Previews: `0.1b-cancelling`, `3.3c-cancelling`.

## V. Settings in tabs (4.1, 4.1b, 4.1c, 4.1d; roadmap milestone 24)

- **Four tabs** in a row under the Settings title and its subtitle, in this order: **General**,
  **New projects**, **Web and domains**, **Ports and network**. The row is drawn like the log
  tabs of 3.4: a 1-point line under the row, the open tab in SemiBold ink with a 2-point
  underline in the accent colour (`primary`), the other tabs in `muted`. Save and Reset stay at
  the right of the header and work across all tabs. Settings opens on General after a restart;
  the open tab is kept while PenDevo runs.
- **Save and Reset are greyed out while nothing is changed** (4.1, 4.1c), as the app already
  does; the old 4.1 drew them enabled.
- **Inside a tab** each former card is a white group with a small heading (14 SemiBold). Most
  fields sit one per row: the label on the left (180 points), the field (up to 300 points) and a
  grey hint on the right. Short values (PHP defaults, port ranges) keep columns with the label
  above the field. Build folder names such as `php-8.3.14-nts-Win32-vs17-x64` and
  `httpd-2.4.71-250101-win64-VS18` show in full, with their version and build ("8.3.14 · NTS
  x64") in grey beside the dropdown.
- **What goes where**:
  - **General (4.1)**: group General (data and projects folders, restart projects, when
    the window is closed, terminal) and group Editor and logs (editor, max size of one log file
    in MB, and the links Open PenDevo log, Show logs folder, Copy diagnostics, Check for updates,
    Clean up orphans). The hints that sat under Network and logs are split beside their fields.
  - **New projects (4.1b)**: group Default builds (PHP, web server, Node.js, Apache version,
    Nginx version, Bun) and group PHP defaults (each project can override).
  - **Web and domains (4.1c)**: group Web proxy and domains (Web proxy port, Proxy Nginx, Domain
    suffix; the DNS part for a suffix other than `.localhost` sits under the suffix in this
    group, as in Q), group Local HTTPS (M) and group Sharing (O.7).
  - **Ports and network (4.1d)**: group Port ranges (first port tried), seven fields in four
    columns, and group Network (HTTP proxy for downloads, with "Leave it empty to connect
    directly." beside it).
- **Unsaved edits**: a tab with a changed field shows a small blue dot (7 points, `primary`) after
  its name. 4.1b shows it with memory_limit changed from 512M to 1G.
- **A field typed wrong**: that tab's dot turns red (`error_dot`), Save stays greyed out and the
  message left of Reset names the tab first ("Web and domains: the HTTPS port must differ from
  the Web proxy port.", `error_text`, wrapped to two lines when long). 4.1d shows it while
  another tab is open.
- **Preview variants** (no design file of their own; they are `--preview` names in
  `crates/app/src/dev/fixtures.rs`): `https` (M.1), `dns` and `suffix` (I, M.7, Q) and
  `sharing` (O.7) open on Web and domains (4.1c); `orphans` (the Clean up orphans dialog over
  Settings) opens on General (4.1). With the tabs they no longer need a tall window to reach
  their part of the page.
- **Dialogs** opened from Settings (Change the domain suffix, Orphans, Install cloudflared) work
  as before from their tab.
- **New project (1.4, 1.4b)**: the runtime and web server fields are no longer split into
  columns. Under Name, Folder, Domain and Aliases they sit one per row as in 4.1b: the label on
  the left (140 points), the field (build dropdowns 300 points, the port 160) and the picked
  build's version in grey beside it ("2.4.71 · x64"). The rows are Runtime (when the template
  allows more than one), the PHP, Node.js or Bun build, Web server and its build ("Apache
  version", "Nginx version"), Framework for Vite, and the Backend or App port. Folder names such
  as `httpd-2.4.71-250207-win64-VS17` show in full. The body scrolls as before; the dialog keeps
  its height.

## W. Loading at start (1.1j, 1.1k; roadmap milestone 26)

The window opens before the engine has loaded. Until the first Snapshot arrives the app shows
a Loading state instead of data.

- **The sidebar is locked.** Until the first Snapshot only the Projects page exists: Projects
  is highlighted as usual and the other items (Databases, Services, Components, Terminal PATH,
  Settings) are greyed out (opacity 0.55) and cannot be clicked, so no other page can be opened.
- **Projects page (1.1j, 1.1k).** The title stays; the subtitle reads "Loading…" instead of the
  counts. The Services strip shows three blank grey chips (`subtle`) and no Manage link. The
  status tabs show no counts. The list keeps its header row; under it a status line names the
  stage that runs now (13, `ink2`) with a thin bar under it (320 × 4 points, `chip` track,
  `primary` fill), then seven placeholder rows: a light dot and grey bars (`chip`) where the
  name, domain, runtime, server and status go, with no buttons.
- **Disabled meanwhile.** Everything that sends a command or needs data is greyed out
  (opacity 0.55 as elsewhere): New project, Search, the status tabs, Filter and Sort. Keyboard
  shortcuts such as Ctrl+N do nothing. Placeholder rows cannot be clicked.
- **The stages.** Before the first Snapshot the engine sends the stage it is in; the screen
  shows it as text. The names are the ones the start's log line uses (roadmap step 26.2), so the
  log and the screen match:

  | Log name | Shown as |
  |---|---|
  | settings | Reading settings… |
  | projects | Reading projects (12)… |
  | databases | Reading databases (3)… |
  | https | Checking HTTPS… |
  | tools | Looking for tools… |
  | leftovers | Looking for services left running… |
  | bin scan | Scanning components in bin (5 of 14)… |
  | repin | Updating version pins… |
  | components | Listing components… |
  | path slots | Checking the terminal PATH… |
  | snapshot | Preparing the pages… |

  The numbers in brackets are counts the engine knows at that point (projects found, database
  instances, build folders done of all folders); a stage without a count shows its text alone.
- **The bar moves by stage, not by time.** Each of the eleven stages is an equal part of the
  bar; during the bin scan the bar also moves with each folder done (1.1k: six stages done and
  5 of 14 folders, 58%). There is no spinner and no animation of its own: the bar and the text
  only change when the engine reports a new stage or folder.
- **A fast start stays quiet.** The placeholders show at once; the status line and the bar show
  only when loading takes longer than 0.3 s, so a start under a second is barely noticed. When
  the first Snapshot arrives the page swaps to its data in one frame, without a fade.
- **Closing during loading.** Closing the window or Quit PenDevo in the tray while PenDevo
  loads closes it at once, whatever Settings › When the window is closed says (the settings are
  not read yet). The engine then starts nothing: no projects, services or DNS server; it stops
  as soon as it can and PenDevo exits.
- **Before the first Snapshot.** Nothing that needs data shows: no Install the Web proxy dialog
  (0.1), no Install the basics (1.1h), no toasts. The tray icon shows at once; its menu offers
  only Open PenDevo, a greyed "Loading…" line and Quit PenDevo until the first Snapshot.

## X. Database instances that start, and closing while they start (1.1, 2.1, tray; closing view)

- **One status per instance.** The Snapshot gives each database instance one status, and every
  place shows it with the same words: Initializing (the first start creates the data folder),
  Starting, Restarting, Running, Stopping, Stopped, Crashed. The Databases page (list line and
  the tag beside the title), the Services strip on the Projects page and the tray's Services
  submenu all read it; no page works it out by itself. The Services page lists no database
  instances, so it has nothing to show.
- **The Services strip** shows a busy instance as `MySQL 8.0 · starting` (or `· initializing`,
  `· restarting`, `· stopping`), with the dot colours of a project row: `primary` while it
  comes up, `warn` while it stops. Starting chips sort with the running ones. Preview:
  `strip-starting`.
- **The tray** adds the status to a busy or crashed instance:
  `mysql-8.4 (mysql-8.4.13-winx64) · :3307 · starting`.
- **Closing while a database starts.** A starting instance counts as running, so Close/Quit asks
  first (Settings permitting) and the window stays on the "Stopping services" view (no design
  file). Closing waits: a start or a data folder creation is never cut short (owner,
  2026-12-03; the Close now link of 26.4b is gone), only Close anyway after the time limit
  below ends it. The view waits for the start to
  finish and then stops the instance cleanly with the others. Its line says what it waits for,
  with a `primary` dot instead of the `warn` dot of the items that stop:
  - first start, while the data folder is made (`mysqld --initialize-insecure`,
    `mariadb-install-db`, `initdb`): `mysql-8.4 (mysql-8.4.13-winx64): creating its data
    folder, this can take a minute on a hard disk; it is stopped right after.`
  - while the server comes up: `mysql-8.4 (mysql-8.4.13-winx64): waiting for it to finish
    starting…`
  - then the usual stopping line (the name alone, `warn` dot).
  The creation of a data folder is never cut. Should PenDevo still be killed during it, the
  half-made folder is found by its marker file and made again on the next start.
  Previews: `closing-starting` (one starting, one creating), `closing-initializing`.
- **Closing while tasks run** (owner, 2026-12-03; roadmap 26.4e). A running task (a download,
  a new project, a backup, an import, a check) counts as running: Close/Quit asks first
  (Settings permitting), and Quit PenDevo? lists each one as `Installing MySQL 8.4.13 ·
  cancelled on quit`. Closing cancels every task, waits until each has run its clean-up and
  reported its end (it does not wait for the task to finish), then stops the services as
  before. The "Stopping services" list shows the tasks first, with a `warn` dot:
  `Installing MySQL 8.4.13: cancelling…`, `Creating project shop: cancelling and removing its
  files…`, and `<task>: cancelling…` for the others (`Backing up shop on mysql-8.4`,
  `Importing into shop on mysql-8.4`, `Checking for new versions`, `Checking for updates`,
  `Downloading Xdebug for PHP 8.4`, `Installing the redis extension for <PHP build>`). Close
  PenDevo in the Install the Web proxy warning (0.1c) takes the same path. Preview:
  `closing-tasks`.
- **Closing during a Cloudflare Disconnect** (roadmap 26.10). Disconnect is not a task and is
  not cancelled: deleting the tunnel can take minutes, and cutting it would leave the tunnel
  half deleted. It counts as running, so Close/Quit asks first and Quit PenDevo? lists
  `Disconnecting Cloudflare: deleting the tunnel…`; the "Stopping services" list shows the
  same line with a `warn` dot after the tasks (and after `Setting up HTTPS: waiting for
  Windows…`), and the services stop once it has ended, within the same 2-minute limit. The
  account files are deleted only after the delete has ended, so a Disconnect cut by Close
  anyway keeps the account: the next start shows Cloudflare as connected and Disconnect can be
  pressed again. Nothing new (Connect, Disconnect) starts while closing. Preview:
  `closing-cloudflare`.
- **Time limit: Close anyway.** After 2 minutes on the "Stopping services" view (room for a
  data folder creation on a hard disk, 75 s seen, followed by MySQL's 20 s or PostgreSQL's
  30 s clean stop), the card adds under the list, in `ink2` 13 px: "This takes longer than 2
  minutes. Close anyway ends what is left at once: a database checks its files on its next
  start, and a data folder that was being made is made again." and a red (Danger) **Close
  anyway** button. The view keeps waiting until it is clicked; when everything ends first,
  the window closes as usual. Close anyway closes the window at once and PenDevo exits; its
  Job Object ends what still runs, and `pendevo.log` names what was left. Preview:
  `closing-limit`.
- **Initializing in the log and the status.** The instance's status is Initializing only while
  its data folder is made, then Starting until the server is up (Databases page, Services strip,
  tray and the closing view all follow). `pendevo.log` gets `mysql-8.4: Stopped -> Initializing
  (creating its data folder)` when the creation starts and `mysql-8.4: Initializing -> Starting,
  data folder made in 54 s` when it ends (an error line with the time when it failed).
- **Opening PenDevo while it closes.** A new start waits up to 10 s for a PenDevo whose window
  has already gone (it still stops its services), then opens. If it is still closing after
  that, a message says so. A PenDevo that runs normally is shown as before.
- **Instance names in lists** (2026-12-03). The "Stopping services" view and the tray's
  Services submenu name a database instance by its name first, then its build folder in
  brackets: `mysql-8.4 (mysql-8.4.13-winx64)`. The name is unique; two instances may share one
  build. Both places use the same label; an instance whose build is missing shows its name only.

## Y. Services without the process table (3.1, 3.4; roadmap 26.7)

- The table "Project web servers and apps" is gone (owner, 2026-12-03). The Services page shows
  only the Web proxy and Mailpit cards; the space below them stays empty, with no hint line.
  The subtitle is "Shared services that are not databases." The Services page behind the 3.4
  dialog follows. Projects keep their processes, PIDs and logs on the Projects screen.
- PenDevo no longer samples the memory of project processes (the table was its only reader).

## Z. Builds deleted by mistake (1.1l, 1.3i, 2.8, 2.8b, 2.8c; roadmap 26.8)

- **A deleted `pendevo.json` keeps the id.** A build folder whose manifest is gone gets back
  the id `builds.json` recorded for the same component and folder name, unless another folder
  of that component holds the id now (a copy). Its new manifest says `source: "hand"`.
- **Pins remember their build.** Next to each pinned build id, projects, database instances
  and the Web proxy's Nginx in Settings save the build's version and folder name
  (`pinned_builds`, `pinned_build`, `nginx_build`). Files from older versions get them at
  the next scan of `bin` (from the manifest, or the folder name `builds.json` recorded).
  When both the manifest and `builds.json` are gone and the folder is recognised under a new
  id, a pin finds it again by folder name and version.
- **A missing build is named, not shown as an id** (D.4). Everywhere a version is shown, a
  missing build shows the remembered version ("PHP 7.4", not "PHP php-7a4c3e21").
- **Project row (1.1l).** A stopped or crashed project with a missing build: the chip of that
  build (runtime or server) turns red, the status reads "PHP 7.4.33 missing" in red (with
  "+1" when two are missing), and **Install** takes the place of Start or Restart. Install
  downloads the same version from the catalog and pins this project, and every project pinned
  to the same missing build, to the new one; a build of that version already in `bin` is
  used without a download. While it downloads the button reads "Installing…". When the
  catalog does not have the version, Install is greyed and its hover says to install another
  build in Components and choose it on the Runtime tab.
- **Project page (1.3i).** The status line under the name adds "PHP 7.4.33 missing" in red;
  Install (primary) takes the place of Start. On the Runtime tab the dropdown shows the
  missing build's folder name, with "7.4.33 · missing" in its list, and a red note: "PHP 7.4.33
  is not in the bin folder. Install puts it back, or choose another build."
- **Instance config (2.8, 2.8b, 2.8c)** gets a **Build** field at the top: the build the
  instance runs, picked by folder name, among the usable builds of the same version line only
  (MySQL and MariaDB: the same series, such as 8.4; PostgreSQL and Redis: the same major
  version). The note next to it says "Only MySQL 8.4 builds can open this instance's data.";
  while the instance runs or is busy the field is greyed with "Stop mysql-8.4 to change its
  build."; a missing build shows in red with how to fix it. The change is saved with Save
  and used on the next start.
- **Start of an instance whose build is missing** does nothing but say so plainly: "mysql-8.4
  cannot start: its MySQL 8.4.3 build (mysql-8.4.3-winx64) is not in the bin folder. Install
  MySQL 8.4.3 in Components, or choose another MySQL 8.4 build in Config." Installing that
  version again unpacks to the same folder name, so the instance finds it at the next scan.
- **`catalog.cache.json`** keeps only what Check for new versions found in the official
  sources (a source that failed keeps its last list). Entries of components no check reads
  (Apache, Nginx, MySQL, MariaDB, PostgreSQL, the CA bundle) are ignored when the cache is
  read, so a stale cache never hides a corrected built-in entry.

## AA. Old Node.js builds (1.1h, 1.3c, 1.4, 5.1; roadmap 28.1)

1. **npm 6 installs once.** npm 6 (Node 10 to 14) writes no `node_modules/.package-lock.json`. After a successful `npm install` or `npm ci`, PenDevo writes `node_modules/.pendevo-npm-install`; when npm's own file is missing, that marker is compared with `package-lock.json` instead (spec: "install only when needed"). npm 7+ projects keep using npm's file, so nothing reinstalls. A `package.json` that names no dependencies (and no workspaces) needs no install at all, with npm or Bun alike: the step is skipped, and it runs again as soon as dependencies are added (roadmap 28.3a).
2. **Corepack only where it ships.** Corepack comes with Node 14.19+ and 16.9+ and is gone from Node 25 on.
   - Install the basics (1.1h) says "For Node projects, with npm and corepack" only for a release that ships it, else "For Node projects, with npm".
   - Terminal PATH (5.1) lists `corepack` under Node.js only when the chosen build has `corepack.cmd`.
   - The Package manager note of a Node project (1.3c) says "Detected from the lockfile. This Node.js build has no corepack: install pnpm or yarn with npm install -g." when the project's build has none.
3. **Templates need a minimum Node.js** (from their docs, 2026-12): Next.js 20.9+, Nuxt 22+, Vite 20.19+ or 22.12+ (also Laravel, whose dev server is Vite). New project (1.4) leaves older installed builds and catalog releases out of the Node.js version list, and passes over an older default (Settings › Defaults) for the newest build the template allows. When something was left out, the template note ends with "<Next.js / Nuxt / Vite> needs Node.js <minimum>; older builds are not offered." Blank and Existing folder take any Node.js. The design screens show only new builds, so they do not change.

## AB. Older Node.js majors in Install component (3.3, 3.3b, 3.3d; roadmap 28.2)

1. **One Node.js release per major from 10 up.** Check for new versions reads `nodejs.org/dist/index.json` and keeps the newest patch of every major from 10 up, so each check finds a newer patch of an old major too. The newest release and the three latest LTS lines are listed as before; the other majors are marked archived. Each hash comes from that version's official `SHASUMS256.txt` over HTTPS; the files are read at the same time, so the check takes about as long as before. If one cannot be read, the Node.js list of the last check is kept. The built-in catalog lists the same majors with their official hashes, so a fresh install has them before any check.
2. *Replaced by AD.5 (roadmap 28.3b): the switch is gone again.* **"Show older versions" is back** at the right of the search box, off when the dialog opens (screens 3.3 and 3.3b show it on, as drawn). On, the archived releases are listed with the others and the list's top line reads "&lt;source&gt;, releases and archives · checked …". Turning it on or off clears the pick. Off, a search that finds nothing says "No build matches. Turn on Show older versions to search the archives." The dialog keeps growing with the window.
3. **End-of-life majors say so.** A Node.js major past the end date of the official release schedule (github.com/nodejs/Release) has "· end of life" in its series title, such as "Node.js 18 · end of life". The dates are a table in the core next to PHP's; a refresh marks each release, and the built-in catalog carries the mark. Screen 3.3d shows the Node.js tab with the switch on.
4. **Node.js rows show their LTS code name** (roadmap 28.3a). The grey note at the right of a Node.js release is the code name of an LTS major, old ones too (Dubnium 10, Erbium 12, Fermium 14, Gallium 16, Hydrogen 18, Iron 20...), from the `lts` field of `index.json`; a major that is not LTS shows nothing, never "archives" or "current release". Other components keep "archives" and "current release".
5. **New project offers no archived release to download** (1.4; roadmap 28.3a). The version lists (Node.js, PHP and the others) leave out archived releases, such as older Node.js majors, unless that version is installed: installed builds are always listed.

## AC. Rows that open by themselves when PenDevo opens (1.1)

1. **Only projects that start with PenDevo open at start.** When PenDevo opens, a row opens by itself only if its project starts with PenDevo (Start when PenDevo opens, or Restart projects that were running): it opens while it starts (or when that start fails) and stays open as before. Every other row is closed at open, even a Not set up project, one running in a terminal, or one with a warning; Re-attached projects that were already running stay closed too. After the app has opened, the rules of the spec apply to changes: a project that starts, crashes, or gets a warning later opens its row.

## AD. Older Bun, Composer and MariaDB lines in Install component (3.3, 3.3d; roadmap 28.3)

Bun and MariaDB follow AB, and Composer keeps one line (point 2): one release per line (the newest patch of each), the older or end-of-life lines marked archived, every Check for new versions finding the newest patch of each line, and official hashes only. If one file of a source cannot be read, that component keeps the list of the last check. The built-in catalog lists the same releases with their official hashes. Bun and Composer releases are now grouped by line in Install component ("Bun 1.3", "Composer 2.8"), like the other components. Screen 3.3d shows the pattern; no new screen.

1. **Bun from 1.1 up.** One GitHub request (`releases?per_page=100`, unauthenticated, so the rate limit is never near) gives the list. The three newest releases are listed as before; the newest patch of every older minor line from 1.1 up is archived. Bun 1.0 has no Windows build. Each hash comes from the release's own `SHASUMS256.txt`, read only for the chosen releases (a release download, not an API call). Bun has no end-of-life schedule, so no line says "end of life". Once a line is more than 100 releases old it drops out of the list.
2. **Composer: only the newest 2.x** (owner, roadmap 28.3b and 29.1). Only `getcomposer.org/versions` is read: its newest stable 2.x version is listed. No other line is offered: not 1.x, because Packagist.org shut down Composer 1 metadata on 2025-09-01, so `require`, `update` and `create-project` no longer work with it, and not the 2.2 LTS line. The download page is not read. The hash comes from the version's `composer.phar.sha256sum`. A Composer 1.x build already in `bin\composer` stays an installed build: Rescan finds it and Terminal PATH can still pick it; PenDevo deletes nothing.
3. **MariaDB from 10.6 up, refreshed.** MariaDB joins the components that Check for new versions refreshes (PHP, Node.js, Redis, Mailpit, Bun, Adminer, cloudflared, Composer and MariaDB; Apache, Nginx, MySQL and PostgreSQL stay built-in lists). The MariaDB REST API (`downloads.mariadb.org/rest-api/mariadb/all-releases/?olderReleases=true`) lists the releases; the newest stable patch of every series from 10.6 up is offered (previews and RCs never), with the SHA-256 the API gives for its `winx64.zip`. The maintained series and their support come from `rest-api/mariadb/`: a series it no longer lists, or whose end-of-life date is past, is end of life, archived and titled "MariaDB 10.6 · end of life". The maintained series (LTS and the current rolling release, such as 13.1) are listed. Of the end-of-life series, only the LTS ones stay (archived), such as 10.6; end-of-life short-term and rolling series (10.7 to 10.10, 11.0 to 11.3, 11.5 to 11.7, 12.0 to 12.2, 13.0) are not offered (owner, roadmap 28.3b). The API gives the support type only of the series it still maintains, so a small table in the core names the LTS series from 10.6 up (10.6, 10.11, 11.4, 11.8, 12.3; a line is added for each new LTS series). This replaces the list of J.2: 10.6 is now archived.
4. **Instances** keep the same-line rule of Z (roadmap 26.8): an archived release changes nothing there.
5. **No "Show older versions" switch** (owner, roadmap 28.3b; replaces AB.2). The lists are short, so Install component lists every release of a component, archived ones too: the supported series first, newest first, then the end-of-life series below with their "end of life" title (PHP by its schedule; Node.js, MariaDB and Composer by the catalog's mark). The search box takes the whole line and matches every release; a search that finds nothing says "No build matches." The list's top line reads "&lt;source&gt;, releases and archives · checked …" when archived releases are listed with the others. The dialog keeps growing with the window. New project still leaves out archived releases that are not installed (AB.5). Screens 3.3, 3.3b, 3.3c and 3.3d show no switch.

## AE. Databases linked to projects (1.1m, 1.3j, 1.4, 1.4b, 1.4c, 1.4d, 1.4e, 2.8, 2.8b, 2.8c, 2.9; roadmap milestone 30)

The decisions are in the roadmap (milestone 30); these screens show them.

1. **Start with** (1.4c, 1.4d, 1.4e). New project gets a "Start with" row after the runtime fields (after Backend port), before On start. It is a multi-select: closed, it shows each chosen instance as a chip with its status dot, name, port and a ✕ that unlinks it, then a chevron; with nothing chosen it says "None". A hint line under it reads "Started before the project; never stopped with it." Joomla, WordPress and Laravel fill it with the first MySQL or MariaDB instance (1.4, 1.4c); other templates start empty (1.4b). The Database and Mail cards are gone: one muted line under On start says "Mail from PHP goes to Mailpit (:1025). Create databases in Databases." (Node and Bun templates keep only the second sentence); the template note keeps its installer hint. The full Joomla form is taller than the dialog at 1100×640, so the form scrolls and the footer stays (1.4).
2. **The open list** (1.4d) groups the instances by engine (MySQL, MariaDB, PostgreSQL, Redis, in that order; a new engine adds a group) with a checkbox, status dot, name, port and running or stopped on each line; the list stays open while boxes are ticked. It opens upward, drawn over the fields above, when there is no room below the field (1.4d). Its last line says instances are added in Databases, with a link. With no instance at all (1.4e) the list shows "No database instances yet. Add one in Databases." with the link.
3. **Project page** (1.3j). The Runtime tab gets the same Start with row, last in the card. Under the card, a "Connection details" block for each linked MySQL, MariaDB or PostgreSQL instance: Host, Port and User with Copy buttons, the password (the masked value with Copy, as on the Databases page, or "none" when the user has none), and a Database line naming the instance's databases with a link to Databases. Copy URL and Open in Databases sit at the top of the block. A linked Redis instance gets the same block with Host, Port and, when it has one, the password (masked, with Copy). Nothing is written into the project's files.
4. **Starting** (1.1m). While a linked instance starts, the project is Starting and its row opens: "Waiting for mysql-8.4…" with the time, the instance as the first process chip, and the project's own processes "waiting for mysql-8.4". When a linked instance does not start, the project start fails: the row is Crashed and says "mysql-8.0 did not start: <reason> · the project was not started", with View log opening the instance's log.
5. **Remove instance** (2.9). Removing an instance that projects start with names them first ("shop-api, blog-wp start with mysql-8.4. Removing it unlinks it from them…") above the Removed list; Stop and delete unlinks it from those projects. Removing an instance always deletes its data folder (owner, 2026-12-04, replacing "kept unless Also delete the data folder is ticked"): the Removed box lists the instance and its config, its logs, the data folder with its databases by name ("3 databases: joomla_demo, shop, old_test") and its link in the named projects; one line under it says "Backups in backups\<name> are kept." The red button says "Stop and delete" for a running instance and "Delete" for a stopped one; no name is typed. Remove instance… is a red link at the bottom left of the instance Config dialog (2.8, 2.8b, 2.8c).

## AF. PostgreSQL 19 (3.3; roadmap 28.5)

1. **PostgreSQL 19 is in the catalog** (19.0, EDB's Windows x64 binary zip). EDB now publishes a `.sha256` file next to each zip; the 19.0 entry carries that official hash. PostgreSQL 14 is archived and end of life: Install component lists it below the supported series, titled "PostgreSQL 14 · end of life", as for Node.js, MariaDB and Composer.
2. **`hosts_file` from 19 on.** PostgreSQL 19 adds the SNI hosts file `pg_hosts.conf`, which initdb writes into the data folder. Because PenDevo names the data folder in `postgresql.conf` instead of passing `-D`, the server would not find it, so the generated `postgresql.conf` names it next to `hba_file` and `ident_file` (kept by PenDevo); for 18 and older the line is only a comment, since they stop at the unknown option.

## AG. PHP projects with Node.js (1.1n, 1.4, 1.4c, 1.4d, 1.4e, 1.4f, 1.4g; roadmap milestone 29)

The decisions are in the roadmap (milestone 29); these screens show them.

1. **Node.js version for PHP projects** (1.4, 1.4c, 1.4d, 1.4e, 1.4g). Every PHP template (Blank with PHP, Joomla, WordPress, Laravel, Existing folder with PHP files) gets a "Node.js version" row after Backend port, before Start with, one field per row like the others. Its first entry is **None**, chosen by default; the installed and downloadable Node.js builds follow. A grey line under it reads "For npm commands such as `npm run build`. PenDevo runs `npm install` on start when package.json exists." With a Node.js chosen, the project's terminal has it on PATH, and `npm install` runs before start when `package.json` exists (install only when needed, as for Node projects). Existing folder with a `package.json` suggests the default Node.js of Settings › Defaults instead of None.
2. **Laravel needs a Node.js** (1.4f). Laravel's Node.js version has no None; the newest build the template allows is chosen (Vite's minimum, AA.3). The grey line reads "Required: Laravel builds its CSS and JS with Vite." On start reads "`composer install`, `npm install` · no extra processes". The template note: "Composer installs the newest Laravel that runs on PHP 8.4 (needs Composer 2). `npm install` and `npm run build` run once when the project is created. For Vite's hot reload, run `npm run dev` in a terminal (the terminal icon on the project's row)." There is no Laravel version choice: `composer create-project laravel/laravel` with no version. New Laravel projects get no "vite" process, so the page loads the built files from `public/build`; Laravel projects that already exist keep their "vite" command. Creating a Laravel project with Composer 1.x says so and asks for Composer 2 (an error message; no screen).
3. **Blank with PHP is really blank** (1.4g). It writes no `index.php` any more. Like Blank with Node.js or Bun, the folder must be missing or empty ("This folder is not empty, use Existing folder"), and the checkbox **Open a terminal in the folder after creating** (on by default, remembered) is shown; the primary button reads **Create and open terminal** when it is ticked, **Create project** when not. The note: "PenDevo creates an empty folder and opens a terminal with PHP 8.4 and Composer on PATH. Run any setup tool there, for example `composer create-project laravel/laravel:^10.0 .` Apache serves the folder as soon as the project starts; nothing is written into it." With a Node.js chosen, the note names it too: "… a terminal with PHP 8.4, Composer and Node.js 24 on PATH …" The project is served and starts as before (it is never Not set up).
4. **Terminal icon on project rows** (1.1, 1.1b, 1.1n). A project's row has a terminal icon button (Phosphor Terminal, `>_`), the same size and style as the Share icon button, in every status (roadmap 36.19), right after the status's buttons: Open, Stop, terminal, Share, ··· when running; Start, terminal, ··· when stopped; View log, Restart, terminal, ··· when crashed; View log, Stop, terminal, ··· when starting or stopping; Open, Stop…, terminal, ··· when started in a terminal. A terminal needs no running project (`composer install`, `npm install`, migrations or `npm run dev` before Start). A Not set up row keeps its "Open terminal" text button and gets no icon; a row with a missing build shows Install and no icon. Its tooltip is "Open terminal with this project's PHP, Composer and Node.js" (Node.js only when one is chosen); a Node or Bun project's names its engine. It does what Open terminal here does. The widest rows (crashed and starting) still fit the actions column. The actions column grows from 196 to 232 points so the five buttons fit; the Project column gives up the space.
5. **Stale `public/hot`** (1.1n). When a running Laravel project has a `public/hot` file whose address does not answer (a Vite dev server that stopped; a Vite started in a terminal gives no warning), its row opens with the amber warning of an opened row, like the wrong port warning of 1.1g: "`public/hot` is left from a Vite dev server that stopped. The page loads CSS and JS from Vite and looks broken." followed by the link **Remove public/hot**, which deletes the file; the warning then goes away. The row is tinted amber and the footer names the warning: the core adds a warning notice "shop-api has a stale public/hot" when the warning appears (it also shows as a toast, like other notices).

## AH. Red Stop and blue outline Start buttons (1.1, 1.3, 2.1, 2.1p, 3.1; owner request after milestone 29)

The design HTML files still show Stop as a Secondary button (white, grey border), and the project page header (1.3) still shows Start as a filled Primary button. This section wins over them; the HTML is not changed.

1. **Stop is red.** Every button that stops a project, a database instance or a shared service uses the DangerOutline look (white, light red border, red text): Stop on running and Starting project rows (1.1), Stop in the project page header (1.3), Stop… for a project started from a terminal (row and header), Stop on a database instance page (2.1, 2.1p), Stop on the Web proxy and Mailpit cards (3.1), Stop in the leftover services dialog and in the leftover services toast. A disabled Stop keeps the normal disabled look (white, grey border, grey text). The red filled Danger button stays in the confirmation dialogs (Stop process, Stop all and quit).
2. **Start is blue outline.** Every button that starts a project, an instance or a service uses the PrimaryOutline look (white, blue border, blue text): Start on stopped project rows (1.1), the project page header (1.3, which was filled blue), database instance pages (2.1, 2.1p) and the Web proxy and Mailpit cards (3.1).
3. Restart is unchanged.

## AI. MongoDB (2.1m, 2.1mb, 2.2, 2.2m, 2.8m, 4.1d; roadmap milestone 17)

The decisions are in the roadmap (milestone 17); these screens show them. Stop is drawn red outline as section AH says.

1. **Add instance** (2.2, 2.2m). The MongoDB segment is enabled (no more "MongoDB · later"). The suggested name is `MongoDB <series>`, Version lists the installed MongoDB builds by folder, and Port starts at 27018. The note says the first start creates an empty data folder in `data\databases\mongodb-<series>`, that authentication is off (anyone on this computer can connect; turn it on later in the instance's Config), that it listens on 127.0.0.1 only, and to install more versions in Components. While no MongoDB instance exists yet, a blue box adds: "MongoDB Shell (`mongosh`, about 63 MB) is downloaded with the first MongoDB instance; PenDevo uses it to make databases and users and to stop MongoDB safely." Once mongosh is installed the box is gone.
2. **Databases screen** (2.1m). MongoDB instances get a MONGODB group in the instance list, after POSTGRESQL and before CACHE. The header has Config, Log, Restart and Stop (no Root password). The Databases card is the same as for the SQL engines: Name, Size, Backup, and Copy URL, Copy .env, Backup, Drop per row, with Import… and + Create database (there is no collections count, as the SQL pages show no table count). Copy URL copies `mongodb://127.0.0.1:<port>/<db>` (with `user:password@` and `?authSource=admin` when authentication is on). Copy .env copies the lines for Laravel with mongodb/laravel-mongodb, shown in its tooltip: `DB_CONNECTION=mongodb`, `DB_URI=<the URL>`, `DB_DATABASE=<db>`.
3. **Users with authentication off** (2.1m). The Users card title reads "Users · authentication off" and holds one line instead of the table: "Anyone on this computer can connect without a user or password; nothing else can (it listens on 127.0.0.1 only). To give projects their own users and passwords, turn on Authentication in Config." with Config as a link to 2.8m. There is no + Create user while authentication is off.
4. **Users with authentication on** (2.1mb). The Users card is the SQL one: + Create user, one row per user with Edit access, Reset password and Delete, and `pendevo_admin` ("all · used by PenDevo itself", "Can't be changed"). Create user, Edit access and Reset password (2.4, 2.5, 2.6) work as for the SQL engines; "All databases" gives the user read and write on every database.
5. **Backup and Import need no thought about Database Tools** (2.1mb). Backup and Import look the same as on the SQL engines. When MongoDB Database Tools are not installed yet, the first Backup greys out that row's Backup and a line at the bottom of the Databases card reads "Getting MongoDB Database Tools… 12 MB of 46 MB · then backing up shop" with a spinner and Cancel (the same look as Downloading Adminer, 2.1x); the backup runs as soon as the tools are in place. The first Import does the same inside the Import dialog (2.7): its progress area first says "Getting MongoDB Database Tools… 12 MB of 46 MB", then imports (no own screen). A backup is `backups\<instance>\<db>-<date>.archive.gz`. In 2.7 for MongoDB the file picker takes `.archive.gz`, `.archive` and a zipped `mongodump` folder, and "Drop all tables first" reads "Drop all collections first". Drop backs up first, as for the SQL engines.
6. **Connection box and Compass** (2.1m, 2.1mb). The box under Users shows the selected database's URL with Copy and the 127.0.0.1 hint, like the SQL box. Where the SQL box has Adminer and HeidiSQL, MongoDB has Compass: when MongoDB Compass is not installed, one small grey line under the URL says "Browse your data with MongoDB Compass, MongoDB's free app." followed by the link **Get Compass ↗** to MongoDB's official download page (`https://www.mongodb.com/try/download/compass`); nothing else. When Compass is installed, the line is gone and an **Open in Compass** button sits right of Copy, in the place of the Adminer and HeidiSQL buttons; it opens Compass with that connection string.
7. **Instance config** (2.8m). An **Authentication** switch comes first after Build, off by default, with "When on, projects connect with a user and password. PenDevo adds its own admin user." When it is switched on and not yet saved, an amber line adds "Projects that connect without a user stop working; create users in Databases after saving." Three fields follow, named by their `mongod.cfg` keys like the other engines: `cacheSizeGB` (the WiredTiger cache in GB, such as 0.5; empty lets MongoDB pick), `maxIncomingConnections` (default 65536) and `slowOpThresholdMs` (default 100); a grey line beside the last explains the first and the last. The override box names `mongod.override.yaml` with **Open mongod.override.yaml**: "PenDevo merges it into `mongod.cfg` on every start and never changes it; the port, listen address, data folder and logs stay PenDevo's." The footer is the same as 2.8c.
8. **Settings › Ports and network** (4.1d). Port ranges gets a **MongoDB** field (27018) after PostgreSQL; Redis and Mailpit SMTP / inbox move one place right, so the second row is full.
9. **Start with** (1.4d, 1.3j; no new screen). The open list gets a MongoDB group after PostgreSQL and before Redis, drawn like the others. On the project page (1.3j) a linked MongoDB instance gets a Connection details block like PostgreSQL's: Host, Port, the URL with Copy URL, Open in Databases and the Database line; User and the masked password appear only when authentication is on.

**What was built** (roadmap 17.2 to 17.7):

10. **Catalog.** Components › MongoDB lists the newest release of each series in `downloads.mongodb.org/current.json` (Community Windows zip, SHA-256 from the feed): 9.0, 8.3, 8.0 and 7.0 supported, 8.2, 6.0, 5.0 and 4.4 end of life and listed below them (section AD); Check for new versions reads the feed again. The zip is about 800 MB, almost all debug symbols: PenDevo leaves out the `.pdb` files, `mongos`, the old `mongo` shell, `Install-Compass.ps1` and the VC++ installers, so a build takes about 75 MB. The same tab lists **MongoDB Shell** and **MongoDB Database Tools** (newest only), which PenDevo installs itself: MongoDB Shell with Add instance or a Start click when it is missing (Start when PenDevo opens and a project start do not download it; they fail with a message to click Start), the Database Tools with the first Backup or Import. MongoDB Shell comes from the GitHub releases of mongodb-js/mongosh, because `mongosh.json` carried a wrong SHA-256.
11. **How an instance runs.** `mongod.exe` runs under the supervisor with `<data>\etc\instances\<instance>\mongod.cfg`, written on every start from the Config fields with `mongod.override.yaml` merged over them; `net.port`, `net.bindIp`, `net.bindIpAll`, `storage.dbPath`, the log settings and `security.authorization` stay PenDevo's, and `mongod.cfg` names the keys it left out of the override. It counts as running once MongoDB Shell gets an answer to `ping`. Stop sends `shutdown` through MongoDB Shell (signed in when authentication is on) and waits up to 30 s, so a document written just before the stop is kept. A MongoDB left running by an earlier session is offered at launch and re-attached like the other engines. The log is `<data>\logs\instances\<instance>\mongod.log`. PenDevo's MongoDB Shell keeps its own settings in `<data>\run\mongosh` with telemetry off.
12. **Authentication.** Turning it on while the instance runs makes `pendevo_admin` (role `root`, password stored with DPAPI) before the restart; when it is missing at a start with authentication on, the instance starts once without authentication to make it. Turning it off only restarts; every user stays. While authentication is on and a database has no project user, its URL and `.env` lines use `pendevo_admin`, like root on MySQL. Create database makes an empty `_pendevo` collection, since MongoDB keeps no empty database; with authentication off the Create database dialog hides its user box and says so.
13. **Compass.** PenDevo finds MongoDB Compass in `%LOCALAPPDATA%\MongoDBCompass`, `Program Files\MongoDB Compass` and the uninstall entries. Open in Compass starts it with the connection string; with authentication on the password is on Compass's command line (Compass offers no other way; the connection is local only). Compass needs MongoDB 7.0 or later, so older series show no Open in Compass.
14. **Backups and imports.** Back up runs `mongodump --archive --gzip` as `pendevo_admin` (the password goes through a temporary config file, never the command line) into `backups\<instance>\<db>-<date>.archive.gz`. Import runs `mongorestore` into the chosen database, renaming the source database, so a backup restores into another name with its documents and indexes; Drop all collections first drops and makes the database again.
15. **PHP.** The `mongodb` extension joins the pinned PECL list (section P): 2.5.10 from the GitHub releases of mongodb/mongo-php-driver for PHP 8.1 to 8.6, 1.20.1 from the PHP for Windows PECL folder for PHP 7.4 and 8.0. A project page connects with `MongoDB\Driver\Manager` and the URL from Copy URL.
16. **Checked with the real servers** (`crates/core/tests/all/real_mongodb.rs`): 9.0.8, 8.3.17, 8.0.38, 7.0.48 and 4.4.32 each start in about 2 s with `cacheSizeGB`, `maxIncomingConnections` and `slowOpThresholdMs` in effect, stop gracefully in about 1 s and keep a document written just before the stop; MongoDB 4.4 ends its log with "Now exiting" where 5.0 and later write "mongod shutdown complete". A PHP page wrote and read a document with authentication on, as a project user, on PHP 8.6 (Apache, extension 2.5.10), 8.0 and 7.4 (Nginx, 1.20.1).

## AJ. Backups card, the backup toast and Import from the instance page (2.1bk, 2.1bkf, 2.7, 2.7b; owner request after milestone 17)

For every engine with backups (MySQL, MariaDB, PostgreSQL, MongoDB). The screens have no design HTML; the previews 2.1bk, 2.1bkf and 2.7b show them.

1. **Backups card** (2.1bk). The instance page gets a third card below Users (on MongoDB with authentication off, below its Users line), drawn like Databases and Users. Its title bar reads **Backups** with a grey "12 backups · 496 MB" and an **Open folder** button that opens `backups\<instance>` in Explorer. The table has Database, Made (date and time), Reason and Size, and per row **Restore**, **Show in folder** and **Delete**, newest first. Restore is a text button; Show in folder is the folder icon button of the Components rows (tooltip "Show in folder") and Delete a red trash icon button with a light red border (tooltip "Delete this backup"). Backups of databases that were dropped are listed too, with a small grey "dropped" after the name while the instance runs. The card shows the newest 10; a link "Show all (12)" under them shows the rest and becomes "Show the newest 10". With no backups the card has one grey line: "No backups yet. Backup on a database row makes one."; until the folder has been read it says "Reading the backups folder…".
2. **Reason.** manual (Backup on a database row), before drop (Drop backs up first) or before import (Import with Back up first). It is part of the file name from now on: `<db>-<yyyy-mm-dd-hhmm>-<reason>.sql.gz` (`.archive.gz` on MongoDB), such as `shop-2026-11-29-1012-manual.sql.gz` or `shop-2026-11-27-1012-before-drop-2.sql.gz` for a second one in the same minute. Backups made before keep their names, are still listed and restored, and show an empty Reason.
3. **Restore** opens Import into a database (2.7b) with that database and that backup chosen as the source ("A PenDevo backup" names the file). It is greyed while the instance is stopped ("Start the instance first"), while a backup or import of that database runs, and for a backup of a database that no longer exists ("shop no longer exists. Create it with + Create database, then Restore."), because Import only imports into an existing database.
4. **Show in folder** selects the file in Explorer. **Delete** asks in the row itself: the reason and size give way to "Delete this backup file?" with a red **Delete** and **Cancel**; it deletes only that file. Delete is greyed while a backup or import of that database runs ("Wait for the backup of shop to end"), and PenDevo refuses it then too.
5. **Backup column link** (2.1bkf). In the Databases table the date in the Backup column ("Nov 29") is a link; "never" stays plain text. Clicking it scrolls the page to the Backups card filtered to that database: a grey chip "shop ×" after the count, which shows every backup again when clicked. The count then counts that database's backups.
6. **Reading the folder.** PenDevo no longer reads the backup folders at start (that cost a disk read per instance on a sleeping HDD). An instance's folder is read on a worker thread the first time its page is shown, and again after each backup, import and Delete.
7. **Backup toast** (2.1bkf). The toast after a backup ("Backed up shop to shop-2026-11-29-1012-manual.sql.gz.") has a **Show in folder** button that selects the new file in Explorer.
8. **Import from the instance page** (2.7, 2.7b). Import is only opened from an instance page (the Import… button and Restore), so the dialog has no instance dropdown: it imports into that instance, shown as plain text beside **Into database**, whose list holds only that instance's databases.

## AK. Instance page cards in a scrolling frame (2.1, 2.1p, 2.1m, 2.1mb, 2.1bk, 2.1bkf; owner request after milestone 17)

For every engine. The instance page has grown long (Databases, Users, Backups, connection), so what scrolls is framed like the Components table (3.2).

1. **Fixed header.** The title, state tag, buttons, the Server/address/folder line and "Start when PenDevo opens" stay at the top and do not scroll.
2. **Frame.** Everything below (the cards) sits in one box filled with the page colour (`paper`), so the white cards stand out inside it, with a 1 pt border and radius 8, the Components table's, from 14 pt under the checkbox down to 16 pt above the bottom of the page. The cards scroll inside it, with the scrollbar inside the box, and keep their own look; 12 pt of padding separates them from the box's border. A date link in the Backup column (AJ 5) scrolls the Backups card to the top of the box, below that padding.

## AL. Pending rows and icon buttons in the instance tables (2.1, 2.1p, 2.1m, 2.1mb, 2.1bk; owner request after milestone 17)

For every engine with databases (MySQL, MariaDB, PostgreSQL, MongoDB). The previews show it: 2.1p a creating and a dropping row, 2.1bk a backing-up row, 2.1m a row asking to cancel its backup, 2.1mb a first MongoDB backup getting Database Tools.

1. **Creating row.** When Create database is sent, the dialog closes and the new database appears at once in the Databases table at its place by name: name greyed, a small blue spinner and "Creating…" in the Size column, nothing in the Backup column and no buttons. When the core reports it done the row becomes a normal one (the list is not read again first, so the row does not blink); when it fails the row goes away and the usual error notice shows. Create database refuses a name that is being created.
2. **Dropping row.** From Back up and drop until the database is gone, its row is greyed with a spinner and "Dropping…" in the Size column. Its only button is the Backup button (below), in its own place, so the backup before the drop can still be cancelled; Drop's place stays empty. A cancelled or failed drop gives the normal row back.
3. **The core tells the UI.** `InstanceView` carries `creating` and `dropping`, the databases whose Create database or Drop runs; a created database joins the list and a dropped one leaves it the moment the job reports.
4. **Icon buttons.** In the Databases rows, Drop is a red trash icon button (DangerOutline, tooltip "Drop database"; it still opens the Drop dialog) and Backup an archive icon button (Phosphor Archive, tooltip "Back up this database"). In the Users rows, Delete is a red trash icon button (tooltip "Delete user", same confirmation). They have the size of the folder and trash buttons of the Backups card (32 by 28). Copy URL, Copy .env, Edit access, Reset password, Set password and Restore stay text buttons. The Backup column starts 28 points further right (232) to leave room for the spinner and "Dropping…".
5. **Backing up.** While a backup of a database runs (also the backup before a drop, and MongoDB's first Database Tools download), its Backup button shows a blue ring turning around the button's centre with an × in its middle, keeping the button's size; its tooltip is "Cancel backup". Hovered, the ring and the × turn red and the border light red, like Drop. Once the backup can no longer be cancelled (the drop after the backup, the point of no return) the ring turns without the ×, nothing happens on hover or click, and the tooltip reads "Finishing…" ("Cancelling…" once a cancel was asked).
6. **Cancel asks in the row.** Clicking the ring does not cancel at once: like the Backups card's Delete, the Backup column text gives way to "Cancel this backup?" and the row's buttons to a red **Cancel backup** and **Keep going**. Cancel backup cancels the task the usual way; Keep going closes the question. When the backup ends meanwhile, the question goes away.
7. **Backup column.** While a backup runs the Backup column reads "Backing up…" in grey (a first MongoDB backup: "Getting Database Tools… 12 of 46 MB", on two lines when the window is narrow), then the new date. The separate line "Getting MongoDB Database Tools… · then backing up" at the bottom of the Databases card and the Cancel link beside Backup are gone (this replaces that part of AI.5). The action cell keeps its width in every state.
8. **PostgreSQL Create database is one psql run.** The create script now ends with the database list query, so the new list comes back in the same `psql` session instead of a second `psql` run and server connection. Measured on this PC (`real_postgres::create_database_timings`, PostgreSQL 17.12 and 18.7): one `psql` run costs about 33 ms (150 to 210 ms cold), the list read 80 to 260 ms, and `CREATE DATABASE` itself 230 to 1050 ms, which is most of the wait: it copies `template1` and flushes it to disk. Before: create script 340 to 1350 ms plus the list 80 to 260 ms (570 to 1610 ms); now 500 to 1580 ms in one run, the saving being the list run. `STRATEGY = FILE_COPY` took 6 to 20 s and `TEMPLATE template0` was no faster, so the default stays; the creating row (1) makes the remaining wait visible.

## AM. Confirm before an import that drops everything (2.7, 2.7b, 2.7c, 2.7d; owner request after milestone 17)

For every engine with Import (MySQL, MariaDB, PostgreSQL, MongoDB), from Import… and from Restore on the Backups card. The previews 2.7c (Back up first ticked) and 2.7d (not ticked) show it; they have no design file.

1. **Import asks first.** With "Drop all tables in <db> before importing" (MongoDB: "Drop all collections in <db> before importing") ticked, Import does not start the import. A red box (`error_box` fill, `error_border` border, `error_text` text) appears in the dialog above the footer, and the body scrolls to it: "Every table in shop will be deleted before the import." (MongoDB: "Every collection in shop…"). Its second line follows Back up first: ticked, "A backup is made first, so you can restore it."; not ticked, in bold, "No backup will be made. This cannot be undone." No second dialog is stacked.
2. **Footer.** While the box shows, the footer has a red filled **Drop tables and import** (MongoDB: **Drop collections and import**), which starts the import, and **Go back**, which returns to Import and Cancel with the form unchanged. Changing any option or field while the box shows also returns to the normal footer. ✕ closes the dialog as before.
3. Without the drop option ticked, Import starts at once as before.

## AN. Git as a component (3.2, 3.3, 5.1; roadmap milestone 31)

Git for Windows is a component like the others. The previews 3.2g (Components, Git tab) and 5.1g (Terminal PATH down to the Git row) show it; they have no design file.

1. **Catalog and refresh.** The built-in catalog holds only the newest Git for Windows release: its 64-bit `.tar.bz2` (the "portable" archive without the self-extractor), checked against the SHA-256 that GitHub publishes for the asset. Check for new versions reads the GitHub releases of git-for-windows/git, skips pre-releases, and offers the newest release of each of the three newest minor lines (for example 2.56, 2.55, 2.54). The newest line is supported; the two older ones are listed below it as end of life.
2. **Versions** follow the download names: `v2.56.1.windows.1` is 2.56.1 and `v2.56.1.windows.2` is 2.56.1.2. A build added by hand is read from `git --version` the same way.
3. **Install** unpacks the `.tar.bz2` into `bin\git\Git-<version>-64-bit`, keeping its hard links. It leaves out two large libraries nothing in Git uses (`libLLVM-*.dll`, `rustc_driver-*.dll`): about 380 MB on disk instead of about 590 MB. The HTML manual (`share\doc\git-doc`) stays, so `git help <command>` opens the command's page in the browser (owner, 2026-12-04). The archive needs no post-install script and PenDevo runs none. The check runs `cmd\git.exe --version` and looks for `bin\bash.exe`, `usr\bin\less.exe` and `usr\bin\ssh.exe`.
4. **Components › Git tab.** Used by says "Terminal PATH" when the build is chosen on Terminal PATH and "project terminals" for the newest build; other builds say "not used". Neither blocks Remove.
5. **Terminal PATH** has a Git row (last), with `git · gitk · git-gui · scalar`. Its link points at the build's `cmd` folder only, never `usr\bin`, so Git's Unix tools (`find`, `sort`, …) never hide Windows' own; Git Bash is not put on PATH either. A second link beside it, `<data>\path\bin`, points at the build's `bin` folder and is not on PATH: Claude Code looks for Git Bash at `..\bin\bash.exe` from the folder of the `git.exe` on PATH (owner, 2026-12-28). Both links are made, switched and removed together; a Git chosen before this rule gets the second one at the next scan. PenDevo's folders come before the rest of the user PATH, so its Git wins over another Git there (for example Laragon's); a Git on the system PATH shows the usual clash line.
6. **Project terminals** (Open terminal here) get the newest installed Git's `cmd` folder first on PATH.
7. PenDevo never reads or writes `~/.gitconfig` or any credentials.

## AO. Meilisearch (2.1s, 2.1sb, 2.2, 2.2m, 2.2s, 2.8s, 4.1d; roadmap milestone 18)

The decisions are in the roadmap (milestone 18); these screens show them.

1. **Add instance** (2.2, 2.2m, 2.2s). The Engine segment gets **Meilisearch** after Redis. The suggested name is `Meilisearch <line>` (such as Meilisearch 1.59), Version lists the installed Meilisearch builds by folder (`meilisearch-1.59.0`), newest first; a build whose line is past its end of life has a grey "end of life" at the right of its row (2.2s shows the list open: the newest of each of the three newest lines, as Check for new versions offers them). Port starts at 7701. The note says the first start creates an empty data folder in `data\databases\meilisearch-<line>`, that the master key is off (anyone on this computer can use it; turn it on in Config), that it listens on 127.0.0.1 only, and to install more versions in Components. A blue box adds: "A data folder opens only with the version line that made it (1.59 here). To move to a newer line, add an instance with it, then Backup on this one and Restore from file… on the new one."
2. **Instance list** (2.1s). Meilisearch instances get a **SEARCH** group after CACHE; the second line reads "127.0.0.1:7701 · 3 indexes".
3. **Instance page** (2.1s, 2.1sb). The header is MongoDB's: Config, Log, Restart and a red outline Stop (no Root password); the Server line names the data folder. In the scrolling frame (section AK) come three cards, in this order: Indexes, the connection box, Backups. The connection box comes before Backups here (unlike the database engines) because it is what projects need and the Backups list can be long.
4. **Indexes card.** Title "Indexes" with a grey "3 indexes · 12,480 documents"; a table with Name (mono) and Documents, one row per index, no buttons: nothing is made, changed or dropped from PenDevo. A grey line under the rows: "Read only. Laravel Scout makes and fills the indexes (`php artisan scout:import`); browse and search them in the dashboard." With no indexes the table gives way to "No indexes yet. Laravel Scout makes them when you import or save a searchable model." While the instance is stopped the card says "Start the instance to see its indexes."
5. **Connection box.** First row: **URL** `http://127.0.0.1:<port>` with **Copy**, **Copy .env** and **Open dashboard ↗**. Copy .env copies the Laravel Scout lines, shown in its tooltip (2.1s): `SCOUT_DRIVER=meilisearch`, `MEILISEARCH_HOST=http://127.0.0.1:<port>`, `MEILISEARCH_KEY=<the key>` (empty while the master key is off). Open dashboard opens Meilisearch's own mini dashboard at the URL in the browser; greyed while the instance is stopped ("Start the instance first"). With the master key off, a grey line follows: "Master key off: anyone on this computer can read and change every index without a key; nothing else can (it listens on 127.0.0.1 only). Turn it on in Config." with Config as a link to 2.8s. With the key on (2.1sb), a second row **Master key** shows the key masked with **Copy**, and the grey line reads "Projects send this key (`MEILISEARCH_KEY` in Copy .env); the dashboard asks for it once." The 127.0.0.1 hint closes the box as on the other engines. The dashboard works with the key on too, so the instance keeps running in the development environment then (the production environment turns the dashboard off).
6. **Backups card** (2.1s). Drawn like the database engines' card (section AJ), but a backup is a dump of the whole instance, so there is no Database column and no Backup button on a row. The title bar reads **Backups** with a grey "3 dumps · 18 MB" and the buttons **Open folder**, **Restore from file…** and **Backup**. Backup asks Meilisearch for a dump and puts it in `backups\<instance>\dump-<yyyy-mm-dd-hhmm>-<reason>.dump`; while it runs a greyed row at the top reads "Backing up…" with a spinner and Backup is greyed (a dump cannot be cancelled). The table has Made, Reason (manual, before restore) and Size, and per row **Restore**, Show in folder (folder icon) and Delete (red trash icon, asking in the row as in AJ.4), newest first; "Show all" after 10 as in AJ.1. With no dumps: "No backups yet. Backup makes a dump of every index."
7. **Restore asks first** (2.1sb). Restore (and Restore from file… after a `.dump` file is picked) opens a red box under that row (`error_box` fill, `error_border` border, `error_text` text), no second dialog: in bold "All data in this instance will be replaced.", then "Meilisearch restarts and imports the dump of <date>; indexes and documents added since then are lost.", a **Back up first** tick box, ticked ("a dump of the data as it is now, so you can go back"; that dump's reason is "before restore"), and the buttons **Cancel** and a red filled **Replace all data**. Only one row asks at a time. While the restore runs the header tag reads "Restoring" with a spinner, the Indexes card says "Importing the dump…", and every button of the Backups card is greyed; the usual toast says when it is done. Restore works on a stopped instance too (it starts it with the dump). If the import fails, the data as it was before is put back and the error shows in the toast and the Log.
8. **Instance config** (2.8s). The Build list holds only builds of the instance's own line ("Stop meilisearch-1.59 to change its build (1.59 builds only)."). A **Master key** switch comes first after Build, off by default: "When on, every request needs the key, the dashboard's too. PenDevo makes a random key; copy it from the instance page." Switched on and not yet saved, an amber line adds "Projects without the key stop working; Copy .env again after saving." Two fields follow, named by their `config.toml` keys: `max_indexing_memory` (such as 2 GiB or 512 MiB) and `max_indexing_threads`, both empty by default so Meilisearch picks (about two thirds of the RAM, half the cores), with a grey line saying so. The override box names `meilisearch.override.toml` with **Open meilisearch.override.toml**: "PenDevo merges it into `config.toml` on every start and never changes it; the address, data and dump folders, environment, master key and logs stay PenDevo's." The footer is the same as 2.8c. The key made when the switch is first turned on is kept while the switch is off, so turning it on again brings the same key back and projects' `.env` lines keep working.
9. **Settings › Ports and network** (4.1d). Port ranges gets a **Meilisearch** field (7701) after Redis; Mailpit SMTP / inbox moves to a third row.
10. **Start with** (1.4d, 1.3j; no new screen). The open list gets a Meilisearch group after Redis, drawn like the others. On the project page (1.3j) a linked Meilisearch instance gets a Connection details block: the URL with Copy URL, Copy .env, Open in Databases, and the masked master key when it is on. The preview variants 1.3js and 1.4ds (no design file) show both.
11. **Components** (3.2, 3.3; no new screen). Components gets a Meilisearch tab. The built-in catalog holds only the newest release; Check for new versions reads the GitHub releases of meilisearch/meilisearch and offers the newest release of each of the three newest lines, the two older lines listed below as end of life (section AD's look). A build is one file, `meilisearch-<version>\meilisearch.exe`. The tab list no longer fits the smallest window, so (owner, 2026-12-04) on Components (3.2, 3.3) and Install component the tab list scrolls, inside a frame drawn like the tab content's frame (section AK), instead of making the tabs smaller. In Install component the tab list's frame is white, like the release list next to it (owner, 2026-12-04).

## AP. A denser Databases list, the Mailpit build and small fixes (2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s, 2.1sb, 2.1g, 2.1gf, 3.1, 3.1b, 3.4, 1.4ds; roadmap milestone 32)

The decisions are in the roadmap (milestone 32); these screens show them.

1. **One line per instance** (every 2.1 screen). Each instance is one line, 26 px high (28 before item 8) with no gap between lines: the status dot (8 px; `ok` running, `disabled` stopped, `error_dot` crashed; while an instance comes up (Initializing, Starting, Restarting) the dot is `primary`, while it stops `warn`, as on the Services strip, section X), the instance label in 13 px (SemiBold on the selected line, Regular on the others; cut with "…" when too long), and the port at the right in mono 12 px `muted` (`:3307`). The selected line has the `chip` fill, a hovered line the `sidebar` fill (`subtle` before item 8), corner radius 6. The second line of the old list (address and count) is gone: it moves to the line's **tooltip** (2.1g shows one open): the label in SemiBold, then in mono the old second line, `127.0.0.1:3310 · 5 databases` (`· 3 indexes` for Meilisearch, `· running` for Redis, `· stopped` or `· crashed` when it does not run). The instance page keeps the full address in its header line, which also gets the database count while the instance runs (the index count for Meilisearch, nothing more for Redis), after the disk size: `Server 8.4.11 · 127.0.0.1:3307 · 88 MB · 3 databases · data\mysql-8.4` (owner, 2026-12-04); its cards list the databases or indexes.
2. **Group headers that fold.** A header is 22 px high, 11 px, 10 px above it (none above the first; item 8 gives its band and colours): a chevron (down while open, right while folded), the group label in SemiBold with its count, `MYSQL · 3`, and at the right "2 running" when any instance of the group runs, with "1 crashed" in `error_text` when one crashed (joined by " · "; nothing when all are stopped), so a folded group still tells what runs and what crashed. The labels stay as they are: MYSQL, MARIADB, POSTGRESQL, MONGODB, CACHE, SEARCH. A click anywhere on the header folds or opens the group; folded groups are saved in the settings and stay folded after a restart. Folding the group of the selected instance keeps its page open. 2.1g shows MONGODB folded.
3. **Engine filter** (2.1g, 2.1gf). From 6 instances up, a row of round chips sits between the title and the first group: **All 10** first, then one chip per engine that has instances, in the group order, named short so more fit: MySQL, MariaDB, Postgres, Mongo, Redis, Meili, each with its count. A chip is 22 px high, fully round, 12 px label and an 11 px count; unselected: `surface` fill, `hatch` border, `ink` label, `muted` count; selected: `primary` fill and border, white label, `primary_tint` count. One chip is selected at a time; clicking the selected engine chip again goes back to All. A filter shows only that engine's group, header included (it can still fold); the selected instance's page stays open even when the filter hides its line. The filter is kept while PenDevo runs and starts at All on the next opening; with fewer than 6 instances the row is not shown and the filter goes back to All, as it does when the filtered engine's last instance is removed. **The chips wrap** to more lines instead of scrolling sideways: the list column is 186 px wide, so a single line would show only All, MySQL and half of MariaDB, and the chips out of sight would need Shift+wheel or a drag to reach, while the decision is that an engine is one click away. With all six engines the chips take three lines (70 px: 2 px between lines, 4 px between chips, 6 px below the row; item 8). The filter row stays at the top; only the groups below it scroll.
4. **Ten instances fit.** At the window's opening size (1100 × 640) the six groups with ten instances all fit open under the filter without scrolling (a few pixels to spare above + Add instance; measured again for item 8); 2.1g shows them with MONGODB folded, 2.1gf with the MySQL chip selected. With more instances the groups scroll as before.
5. **Mailpit Build list** (3.1, 3.1b; 3.4 behind its dialog). The Mailpit card gets a line under its details: "Build", a list 256 px wide and 28 px high, and a grey "Applies on the next start." The list holds **Newest installed** first, the default, which shows the build it picks in grey ("Newest installed (mailpit-1.27.10)"), then every installed Mailpit build by folder name in mono with its version at the right, newest first, and a grey line "Install more builds in Components." with Components as a link (3.1b shows it open). Newest installed follows new installs; a picked build stays until it is changed. A change never restarts Mailpit by itself: the new build is used the next time Mailpit starts, by Start, Restart or a PenDevo start. If the picked build is deleted from bin, the list falls back to Newest installed.
6. **Start with has a height limit** (1.4ds). The open list of Start with in New project is at most 280 px high, and never higher than the room between the field and the dialog's title bar (8 px kept free), so at the smallest window it no longer covers the title. The groups scroll inside it (a thin scrollbar at the right); the line "Instances are added and configured in Databases." stays at the bottom. 1.4ds is 1.4d with a Meilisearch group (design updates AO.10), the list scrolled to the top. The project page (1.3j) uses the same list and the same limit.
7. **A file that is not a Meilisearch dump** (no new screen). Before a restore, PenDevo reads the start of the `.dump` file. A file that is not a Meilisearch dump stops there, before anything else: Restore from file… does not open the red "All data in this instance will be replaced." box, and Restore on a listed dump does nothing more; the instance is not stopped or changed and no "before restore" dump is made. The usual error toast says "`<file name>` is not a Meilisearch dump. Nothing was restored; pick a .dump file made by Backup or by Meilisearch.", and the Log gets the same line. This replaces Meilisearch's own "file is being used by another process".
8. **Group headers on a band, rows indented** (2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s, 2.1sb, 2.1g, 2.1gf; roadmap 32.4; owner, 2026-12-04: headers and their instances read as one list). Each group header sits on a band the full width of the list in `subtle` (#F5F4EF, the fill of the Name / Size / Backup header row of the cards at the right), corner radius 4, 22 px high; its text is `ink2` instead of `muted` (label SemiBold as before, "2 running" Regular, "1 crashed" still `error_text`), the chevron `ink2` too. The instance lines below a header start 12 px in from the band's left edge (their fills, selected `chip` and hovered `sidebar`, start there too, corner radius 6), are **26 px** high, with 8 px padding at the left, 6 px at the right and 6 px between the dot and the label, so the label keeps the room it had before the indent ("PostgreSQL 18.7" and "Meilisearch 1.59" still fit uncut). Groups are 10 px apart; a header has no space above its first line. The filter chips are 2 px apart between lines (4 px side by side) with 6 px under the row, and when the filter row shows, the title "Databases" has 10 px under it instead of 14. Measured in the 2.1g render at 1100 × 640: with all ten instances open the last line ends 3 px above the bottom of the list (8 px more above + Add instance); with MONGODB folded, as drawn, 29 px are free. A hovered line is one step lighter than the header band, in `sidebar` (#F7F6F1), so only the headers carry the strongest fill (owner, at approval). The list column itself is `surface` (white), as the screens draw it; the app had drawn it in `sidebar`, where that hover would not show (roadmap 32.5).
9. **The list spaced out** (every 2.1 screen; roadmap 37.8; owner, 2026-12-07: the selected line's fill touched its group header and the lines touched each other). Instance lines are **30 px** high instead of 26, with 2 px between two lines and 4 px between a group header and its first line, so the selected and hovered fills never touch a header or each other. Everything else in item 8 stays (22 px headers, 10 px between groups, the 12 px indent, the paddings). This replaces the heights in items 1 and 8 and the measures in items 4 and 8: at 1100 × 640 the ten instances of 2.1g no longer all fit, so with MONGODB folded the SEARCH group sits at the bottom edge and the list scrolls.

## AQ. The PenDevo command on the Terminal PATH (5.1, 5.1h; roadmap 22.4)

The decisions are in the roadmap (milestone 22, decision 2); these screens show them.

1. **A first row, PenDevo command**, above PHP in the Terminal PATH table (5.1). Commands column: "PenDevo command" with `pendevo` in mono below, like the other rows. Build column: a 36 × 20 switch (`control` off, `primary` on, the knob in `surface`), then "Off" in `muted` or "On" in `ink`, 13 px, 10 px after the switch. New terminals run column: as on the other rows: a green **PenDevo** chip with `<data>\path\pendevo\pendevo.exe` (5.1h), "Not found in new terminals", **Not from PenDevo** with another program's path, or the red and amber boxes when another `pendevo` wins while the row is on.
2. **Off by default** ("nothing goes on PATH by itself"). Turned on, PenDevo copies `pendevo-cli.exe` from its own folder to `<data>\path\pendevo\pendevo.exe`, with a small `pendevo-app.txt` next to it that names `pendevo.exe`, and that folder joins PenDevo's folders on the user PATH (once, with `WM_SETTINGCHANGE`, as in section S). The toast says that new terminals run `pendevo` and that terminals and editors already open keep the old PATH; the grey line above the table says so for every row. Turned off, the copy and the PATH entry go (the PATH entry stays while a slot is set, as the slot folders do).
3. **Without `pendevo-cli.exe`** next to `pendevo.exe` the switch is drawn in `line` and cannot be clicked, and a line in `warn_text` under the row says "pendevo-cli.exe is missing next to pendevo.exe, so the command cannot be turned on." (preview 5.1n, no design file). When the row was on before, the switch can still turn it off and the line says the copy on PATH is not updated.
4. **After an update** PenDevo makes the copy again at start when it differs from `pendevo-cli.exe`: the sizes and modified times are compared, and the files are read only when the sizes match but the times do not, so a start from an HDD reads no more than two file entries. A copy in use by a running command is renamed to `pendevo.exe.old` and removed at a later start.
5. **The copy finds the app**: run from `<root>\data\path\pendevo\`, the command looks for `pendevo.exe` named in `pendevo-app.txt`, then in `<root>`, and uses that data folder; it never starts itself.
6. **Spec rule 11** (no executables outside PenDevo's own folders): the copy lives in `<data>`, one of PenDevo's own folders, so the rule holds. Like the slot folders it is written only when the user turns the row on.
7. **Release**: `pendevo-cli.exe` ships next to `pendevo.exe` in the release folder; `cargo build --release` builds both.

## AR. Starting a project starts the Web proxy (1.1, 1.3, 3.1, tray; roadmap 22.6)

Owner, 2026-12-05 (roadmap milestone 22, decision 5). No new screen.

1. **The proxy starts with a project.** When a project starts (Start on its row or page, Restart, Start in the tray, Start when PenDevo opens, "Restart projects that were running", or `pendevo start`) and the Web proxy is installed (an Nginx build it can run on) but does not run, the proxy starts too, alongside the project and the instances of its Start with, so the project's address answers. The proxy's own "Start when PenDevo opens" (3.1) still decides whether it starts when PenDevo opens without a project to start.
2. **What is left alone.** A proxy that runs, starts or stops already, or that crashed and is being restarted by itself, is not started again. Stop on a project leaves the proxy running (other projects and shares go through it); Stop on the Services page stops it until the next project start.
3. **A proxy that fails** shows the usual error toast ("The Web proxy did not start. …"). The project goes on starting and stays reachable on its own port.
4. **Without the Web proxy** nothing changes: the project runs on its own port, and nothing asks for the proxy. `pendevo start` and `pendevo describe` then say that the address needs the Web proxy and give the project's own address, `http://127.0.0.1:<port>/` (`url_note` and `direct_url` in `--json`); they say the same when the proxy is installed but stopped or crashed, with `pendevo start proxy` as the next step.

## AS. Safety layers for restore, import with drop tables, and drop (2.7, 2.7b, Drop database; roadmap 22.7a)

Drop database makes no backup any more: see BV (roadmap 42.6a). The rest of this section stands.

Owner, 2026-12-05. No new screen and no layout change: the Import dialog (2.7, Restore on the Backups card as 2.7b) and Drop database run the same core code as `pendevo db restore`, `pendevo db import --drop-tables` and `pendevo db drop`, and only their texts change.

1. **Checked first.** A restore (one of PenDevo's backups) or an import with "Drop all tables first" checks the free disk space on the data drive (the database's size plus the file's size; the message says what is needed and what is free) and the file: a `.gz` must be a whole gzip file, a `.zip` must read whole, and the dump must fit the engine. A restore takes only the engine's own dump (`mysqldump`/`mariadb-dump`, `pg_dump`, `mongodump` archive); an import with drop tables also takes phpMyAdmin, Adminer and other SQL text, and refuses only another engine's dump, a binary file or an empty one. A drop checks the free space for its backup. The task's step shows "Checking the file".
2. **The backup made first** must read back whole (a full gzip pass and the engine's dump header) before anything is changed; one that does not is removed and the task fails with "nothing was changed". A restore always backs up first, whatever "Back up first" says. The step shows "Checking the backup".
3. **Trial load.** The file is loaded into a temporary `<name>__restore_check` database first and dropped afterwards (step "Trial load"); a failure stops the task with "The trial load failed, so nothing was changed." The app always does it; `--quick` skips it in the CLI. Drop has no trial.
4. **A failed load puts the backup back** (step "Putting the backup back… cannot be cancelled", no Cancel), and the failure says so.
5. **Naming and keeping.** The success toast of an import names the backup made first ("restoring it undoes the import"); the drop toast names its backup and says to create the database again and restore it. The last 5 safety backups (Before drop, Before import, Before restore) of each database are kept and older ones are removed after a new one is made; manual backups and the backup being restored are never removed.
6. **"Back up first" on a restore.** When the Import dialog restores one of the instance's backups (the source is "A PenDevo backup"), the "Back up first" box shows ticked and greyed out, and its line ends with "· always for a restore", since a restore always backs up first (point 2). The layout does not change.

## AT. Check for new versions reads every source at once (3.2c, 3.2d; roadmap 22.8a)

Owner, 2026-12-05. New screens 3.2c (a check that runs) and 3.2d (a check that ended with a source that could not be read). The Components page keeps one Check for new versions button for every component; `pendevo components refresh` runs the same check.

1. **All sources at the same time.** The official sources (windows.php.net, nodejs.org, getcomposer.org, downloads.mariadb.org, downloads.mongodb.org and GitHub) are read at the same time. What each one found is saved when the check ends; a source that could not be read keeps the versions it gave before.
2. **The button counts.** While a check runs the button reads "Checking… 5 of 14" (sources read of sources asked), greyed out, with a Cancel link on its left. A cancelled check changes nothing and the tabs go back to what they showed before.
3. **Each tab says how its source did**, left of the count and the red attention badge: a small blue spinner until its source is read; then a blue "2 new" pill with the versions PenDevo did not list before, until the tab is opened; nothing when it is up to date; or an amber ⚠ when the source could not be read (its tooltip says why). The MongoDB tab covers MongoDB, MongoDB Shell and MongoDB Database Tools.
4. **A failed source on its tab.** The open tab of a source that could not be read shows an amber box above the grey hint: "Could not check MariaDB versions:" in bold, the reason with the next step, and a Try again button on the right that checks only that source again (greyed out while a check runs).
5. **One toast at the end** instead of one per failure: "Checked 14 sources: 5 new versions." (success), or a warning naming the sources that could not be checked, with "Open its tab to see why and try again." A check of some sources does not change "checked …" of the whole list.

## AU. Settings changed elsewhere, and Start waits for HTTP (1.1o, 1.3k, 1.3l, 1.3m, 2.8d, 4.1e; roadmap 22.12, 22.13)

Owner, 2026-12-05. Approved on 2026-12-05 with one change (item 4: a project that gives no HTTP answer in time keeps running); built in 22.12 and 22.13.

1. **The band (1.3k, 2.8d, 4.1e).** A project page, Instance config and Settings keep a copy of the settings as they were when opened. When the real settings change while there are unsaved edits (the pendevo command, the tray, another page), an amber band (`warn_box`, radius 8, 14 × 10 padding, `warn_text`) shows at once at the top: on the project page under the header, above the tab list and the tab; in Settings under the title, above the tab row; in Instance config as the first thing in the body. It reads "Changed elsewhere while you were editing" (13 px SemiBold), then one line per changed setting, 12 px: the setting's name ("Runtime › PHP", "PHP › memory_limit", "New projects › Web server"; with its tab first where the page has tabs, the option's own name in Instance config) and `old → new` in mono. A build is named by its version ("8.3.14 → 8.4.15"), not its build id. The core lists the differences (`setting_changes`), and `pendevo config --json` lists what it changed the same way ("Runtime › PHP: 8.3.28 → 8.4.15").
2. **Its buttons.** **Keep my edits** and **Load the new values**, small (26 px) secondary buttons, on the right of the band on a wide page, under the lines in the dialog (narrower than 640 px). Keep my edits hides the band; Save then writes the edited version as the page shows it, so it puts back the values changed elsewhere (their fields count as unsaved changes from then on). Load the new values reads every setting again, drops all unsaved edits, makes the loaded values the new starting copy, and Save is no longer lit. In Instance config (2.8 to 2.8s) Save, like the project page's, is lit only while the dialog differs from its starting copy, so a dialog just opened shows it dimmed (owner, 2026-12-05; 2.8, 2.8b and 2.8c show it so). With no unsaved edits there is no band: the page just shows the new values. The page's own Save is never seen as a change from elsewhere.
3. **Starting until the URL answers (1.1o, 1.3l).** After Start, Restart or Start with, a project stays **Starting** (blue) until its URL answers HTTP (any status, the check `pendevo start` makes), then Running. Its open row says "Waiting for http://shop-next.localhost to answer · 12 s" in `primary_dark` above the process chips, where 1.1b and 1.1m show their step. The project page shows Starting in the header, and the log gets PenDevo's own line "Port 3000 is open · waiting for http://shop-next.localhost to answer" in grey (in the dev server's log, or in the web server's console log of a PHP project). The check asks the project's own server first, then the Web proxy when it runs; the address shown is the one Open uses, or `http://127.0.0.1:<port>` without the proxy.
4. **No answer within the start timeout (1.1o, 1.3m).** Approved with this change (owner, 2026-12-05): the project is not stopped and not Crashed. It keeps running, as after `pendevo start`, and shows **Running** with an amber warning: in its open row "No HTTP answer from http://landing-nuxt.localhost after 120 s" (`warn_text`, 12 px) with a tiny View log button that opens the Logs tab, where the error line of a crash would be; on the project page an amber band (`warn_box`, radius 8, 14 × 8 padding) under the header, "No HTTP answer from http://shop-next.localhost after 120 s · PenDevo keeps checking", with View log on the other tabs. The log gets PenDevo's amber lines "No HTTP answer from … after 120 s. Still checking." and, for a Node.js or Bun project, "A slow first build needs a longer start timeout (Node tab)." PenDevo keeps checking every 3 seconds; when the page answers, the warning goes, the status stays Running and the log gets "http://… answers now." in grey. The core keeps where the check stands in the Snapshot (`ProjectView.http`: Waiting, which shows as Starting, or NotAnswering, which shows as Running with the warning). The 1.1o footer has no toast: the app does not announce the wait.

## AV. Copy AI rules on the Terminal PATH (5.1h; roadmap 22.14)

Owner, 2026-12-05: instead of an MCP server, AI coding tools use the `pendevo` command, with `pendevo help ai` for their instructions and `pendevo help --json` for the whole command map. To be approved by the owner.

1. **A grey box under the PenDevo command row** while the command is on (5.1h): `subtle` fill, radius 8, 10 × 8 padding, inside the row's 14 px side padding and 7 px under the row, as the red and amber boxes of the other rows. Its text, 12 px `ink2`: "For AI coding tools: copy the rules for using `pendevo` and paste them into CLAUDE.md, AGENTS.md or the tool's own instructions." (`pendevo` in mono). On the right a 28 px secondary button **Copy AI rules**. With the command off (5.1) the box is not shown, since the rules tell the tool to run `pendevo`.
2. **What it copies**: the exact text `pendevo help ai` prints. The text lives once, in the core (`pendevo_command::AI_RULES`), and the CLI prints the same constant. PenDevo writes it into no file; the user pastes it where the tool reads its instructions.
3. **After a click** the button reads "Copied" for 2 seconds; there is no toast.
4. **`pendevo help --json`** (no screen): one short JSON document on one line (under 20 KB) in the usual `{ok, command, exit_code, result}` envelope: the JSON envelope, the exit codes, the shared options, and for each command and db and components command its usage, one-line summary, whether it needs `--yes`, its options (name, aliases, value, default, short meaning, `--yes` need; a shared option such as `--timeout` has its meaning only in the shared options; `--json` and `--yes` are left out of the commands) and the field names of its `--json` result; the seven tools (php, composer, npm, npx, node, bun, bunx) are one entry naming them. `pendevo help <command> --json` gives one command's full help: arguments, whole meanings, the result shape, notes, next step, AI rules, examples and the help text. Both are read from the text help, so they cannot differ from it.

## AW. Self-update: the update check, the update and its screens (1.1p, 4.1, 4.1f, 4.1g, 4.1h, 4.1i, 4.2, 4.2b, 4.2c, 4.2d, 4.2e; roadmap 27.2, 27.3)

Roadmap milestone 27, decisions 2 to 4. The check (items 1 to 7) is built in 27.2; the update itself (items 8 to 11, 12 to 16) in 27.3. The screens wait for the owner's approval.

1. **Network rule (owner, 2026-12-03).** This replaces the spec's rule that PenDevo uses the network only on user action, and the spec's "Check for updates runs only when clicked" (4.1), for this one request: PenDevo asks GitHub for its newest release **once a day by itself**. Everything else still needs a user action (Downloads rule 11). The daily check only reads: one request to `api.github.com/repos/pencodio/pendevo/releases/latest` and, when that release is newer, its `pendevo-manifest.json`. Nothing is downloaded or installed until the user clicks Update and restart. The request carries the User-Agent `PenDevo/<version>` and nothing about the user; it goes through the HTTP proxy for downloads, IPv4 first, with the downloader's timeouts and 30 s in all.
2. **When.** The first automatic check runs a minute after PenDevo starts, then a day after the last check (automatic or clicked); `<data>\update-check.json` keeps the time of the last check, the skipped version and the release found, so a release found yesterday still shows after a restart and a release that is now installed is forgotten. A failed automatic check (offline, GitHub's rate limit with HTTP 403 or 429) is only logged and is tried again **an hour later** (owner, 2026-12-05; it was a day); a clicked check that fails also moves the next automatic one to an hour later. The retry time is kept in `update-check.json` (`retry_at_ms`).
3. **What counts as newer.** Versions compare as semver (`0.10.0` > `0.9.9`, `1.0.0-beta` < `1.0.0`). Drafts and pre-releases are never offered. A newer release is offered only when it has `pendevo-manifest.json` for its own version and a zip of the size the manifest gives, both under `github.com/pencodio/pendevo/releases/download/`; otherwise a clicked check says why. No published release counts as up to date.
4. **Settings › General › Updates (4.1f to 4.1i)**, a third group under Editor and logs (at the minimum size it is below the fold of 4.1). Row Installed version: "PenDevo 0.2.0" and a **Check for updates** button (it moved here from the links of Editor and logs); right of it what the last check found, 12 px: "Checked today at 09:00: this is the newest version." (4.1h), "…: PenDevo 0.3.0 is available." (4.1f), "Not checked yet.", or in `error_text` "Cannot check for updates: " and the reason with the next step (4.1i; offline: "GitHub could not be reached (…). Check the internet connection and try again."; rate limit: "GitHub has limited how often this PC may ask. Try again in an hour."). While a clicked check runs the button is greyed and the right column shows a spinner, "Checking for updates…" and Cancel (4.1g). Under it the checkbox **Check for updates once a day** (on by default, saved with Save like the other settings, `check_for_updates_daily` in `settings.json`) and "Nothing is downloaded until you click Update and restart." in grey.
5. **A newer release (4.1f).** Under the rows, a `primary_tint` box (radius 8, 14 × 12 padding): an arrow-up circle icon and "PenDevo 0.3.0 is available" (14 px SemiBold), on the right "Published Nov 27, 2026 · 18 MB" in grey; the release notes from GitHub in a white inset box that scrolls past 150 px (headings in bold, list items with a bullet, Markdown marks left out); then **Update and restart** (primary), **Skip this version** and the link Release page.
6. **Update available in the sidebar (1.1p, every page).** While a newer release is shown, the bottom of the sidebar has a `primary_tint` box (52 px, radius 8, 16 px above the bottom): the arrow-up circle icon, "Update available" (13 px SemiBold, `primary_dark`) and "PenDevo 0.3.0" (12 px). A click opens Settings › General scrolled to Updates. There is no toast: the check is quiet.
7. **Skip this version** hides the release (box and sidebar) until a newer version comes out. A clicked Check for updates shows a skipped version again and forgets the skip; the automatic check keeps it hidden.
8. **Update to PenDevo 0.3.0 (4.2)**, the dialog of decision 4: "PenDevo downloads `pendevo-0.3.0-windows-x64.zip` (18 MB) and checks its SHA-256. Then it stops what runs, replaces its files and restarts." Then "Stopped now, started again after the restart" (13 px SemiBold) and a `subtle` box listing the Web proxy, every running project, every running database instance ("MySQL 8.4 · :3307") and Mailpit, and running tasks with "· cancelled, not started again"; with nothing running, "Nothing runs now, so nothing is stopped." instead. Under it in grey: "If PenDevo 0.3.0 does not start, the next launch goes back to 0.2.0 by itself." Buttons Cancel and **Update and restart**: the update runs from PenDevo itself and the dialog turns into its progress (4.2b); no browser opens.
9. **Progress (4.2b).** The dialog "Updating to PenDevo 0.3.0" lists the four steps: Download `pendevo-0.3.0-windows-x64.zip` (with a 240 px bar and "7.2 MB of 18 MB" under it), Check the size and SHA-256 against the release manifest, Stop projects, databases and services, Replace PenDevo's files and restart. A done step has a green tick, the running one a blue spinner and SemiBold text, the next ones a grey circle. "Nothing is changed until the download has passed the check." in grey; Cancel only while it downloads. Closing the dialog only hides it.
10. **Errors (4.2c, 4.2d).** "PenDevo 0.3.0 was not installed", with a red box: "The download does not match the release manifest", "It may have been damaged on the way, or changed. It was deleted." and the expected and found SHA-256 in mono (4.2c); or "The download failed" and the reason (4.2d). Then "Nothing was changed: PenDevo and everything it runs stay as they are." Buttons Close and **Try again**.
11. **Rolled back (4.2e).** When the new version did not start, the next launch goes back to the `.old` files by itself (decision 4) and shows "The update did not start" once: "PenDevo 0.3.0 did not start, so PenDevo went back to 0.2.0 by itself. Projects, databases and settings were not changed, and what ran before the update was started again.", "Why" with the reason in a grey mono box, and "The next check offers 0.3.0 again, unless you skip it." in grey. Buttons Skip this version and **OK**.
12. **Replace in place (27.3, decision 3).** The zip goes to `<data>\update\` over HTTPS (the downloader, IPv4 first); its size and SHA-256 must match the manifest before anything else happens, then `pendevo.exe` and `pendevo-cli.exe` are taken out to `<data>\update\<version>\` and the zip is deleted. Once everything has stopped (as quitting stops it; after 120 s the files are replaced anyway and what still runs ends with the old PenDevo), each new file is copied next to the old one as `.new`, then each running file is renamed to `.old` and the new one takes its name; any step that fails puts everything back. `<data>\update\pending.json` keeps the two versions and what ran. The window closes, and the old process starts the new `pendevo.exe` as its last work. The PATH copy of the command is refreshed by the new version's start, as on every start.
13. **Restart and rollback (27.3, decision 4).** The new version notes in `pending.json` that it has loaded, starts again what ran before (the Web proxy, Mailpit, the database instances and the projects; cancelled tasks are not started again) and deletes the `.old` files once nothing runs from them. The old process watches it: when it ends before it has loaded, or has not loaded within 120 s, the old process ends it, puts the `.old` files back, writes `<data>\update\rolled-back.json` with the reason ("PenDevo 0.3.0 ended with exit code 3 before it finished starting.") and starts the old version, which shows 4.2e once and starts what ran. When nothing watched (the PC was turned off), the next start of the new version sees that its earlier start never loaded and goes back by itself. A start that hands over to another PenDevo ends with exit code 75, which the watch and the `pendevo` command wait through.
14. **Folder not writable (27.3).** Before the download, PenDevo checks that it runs as `pendevo.exe` from a folder it can write (a probe file). Under Program Files, say, the failure dialog shows in the 4.2d layout "PenDevo cannot replace its files" and the reason with the next step (move PenDevo to a folder of your own); nothing was downloaded or changed. The same heading shows when the swap itself fails after the stop; then what ran is started again. This error keeps the 4.2d layout; there is no screen of its own (owner, 2026-12-05).
15. **Close of a failed update** forgets the failure, so Update and restart shows the confirmation (4.2) again; Try again starts over at the download.
16. **The `pendevo` command (27.3).** `pendevo version` names a newer release when the last check found one (read from `update-check.json`, also when PenDevo does not run). `pendevo update --check` checks as the Settings button does. `pendevo update --yes` installs the release (checking first when none is known), prints the download's progress and waits for the restarted PenDevo: exit 0 when the new version runs, exit 1 with error kind `rolled_back` and the reason when PenDevo went back. Without `--yes` (and without `--check`) nothing happens: it says what the update would install and stop, with exit code 2. `help ai` says to update only when the user asked.

## AX. The Local HTTPS CA's last day and Renew (4.1j, 4.1k, 4.3; roadmap 36.3)

1. **The CA's last day (4.1j).** While local HTTPS is on, Settings › Web and domains › Local
   HTTPS shows a line under the green state line: "Valid until 6 Dec 2036" (grey, 12 px), with
   a **Renew** button at the right end of the same row. The HTTPS port row with Set up HTTPS and
   Remove stays under it. The day is the CA's end date in UTC, written day, month, year.
2. **Under 90 days left (4.1k).** The line turns into a warning in the theme's warning colour,
   as the folder warnings on General: "Valid until 14 Feb 2027, 76 days from now. Renew it
   before then, or browsers warn on every project." ("…, 1 day from now", "…, which is today",
   and "Ended on 14 Feb 2027. Renew it now: browsers warn on every project." once it has passed). Renew is then the blue primary button.
   The days are counted against the clock when the page is drawn, so the warning appears by
   itself in a PenDevo left open.
3. **Renew asks once (4.3).** Renew opens "Renew the PenDevo CA": "Windows will ask twice: to
   add the new certificate and to remove the old one. Running projects that call other
   projects over HTTPS need a restart." and, grey, "Project certificates are made again with
   the new CA. If you answer No, the old CA keeps working." Buttons Cancel and **Renew**.
4. **Renew runs like Set up HTTPS.** The buttons grey out and the grey line "Waiting for the
   Windows Security Warning dialog…" shows; closing PenDevo waits for it as for Set up
   ("Renewing the HTTPS CA: waiting for Windows…"). PenDevo makes a new CA (three years since BH) and
   saves it beside the old one, Windows asks to add it, then to remove the old one; only then
   does the new CA replace the old files, and the proxy reload makes every project certificate
   again (they were signed by the old CA). A No or a failure at any step keeps the old CA in
   use and says so in a red toast; after a No to removing the old CA, the new one is taken
   out of Windows again (Windows asks once more). Success shows a green toast: "The PenDevo CA
   is renewed and valid until 3 Dec 2036. Restart running projects that call other projects
   over HTTPS." The `pendevo` command has no renew command.
5. **Project certificates are checked once a day** while PenDevo runs: one that has fewer than
   30 days left is made again and the Web proxy reloads, so a PenDevo left running never serves
   an expired certificate.

## AY. A notice when PenDevo is over six months old (1.1q; roadmap 36.4)

1. **The release day is built in.** The release script (`scripts/make-release.ps1`, run by the
   release workflow) builds both exes with `PENDEVO_RELEASE_DATE` set to the day of the build
   (UTC). A build without it (a developer's build) has no release day and never shows the
   notice.
2. **The notice (1.1q).** More than six calendar months after the release day (released 12 May,
   old from 13 Nov), while there may be something to update to (item 6), the Projects page
   shows one slim line between its header and the Services strip, in the warning box of the folder warnings: a clock icon, "This PenDevo is from 12 May
   2026, over 6 months old. Update to get new builds and fixes." (12 px, warning colour), then a
   small **Check for updates** button, the link **Hide for 30 days** and a close button (×,
   tooltip "Hide until PenDevo starts again"). The day is written as the CA's last day (AX).
   The age is counted against the clock when the page is drawn, so the line appears by itself
   in a PenDevo left open. Projects was picked because it is the page the user sees first; the
   line takes one row and nothing else on the page moves when it is hidden.
3. **Check for updates** runs the usual check (as the Settings button does) and opens Settings ›
   General at its Updates group, where the check runs and a newer release shows with Update
   and restart. Nothing is downloaded by itself.
4. **Hiding.** The close button hides the line until PenDevo starts again. Hide for 30 days
   keeps it away for 30 days, also across starts (kept in `update-check.json`); after them it
   comes back while PenDevo is still old.
5. **The `pendevo` command.** `pendevo version --json` adds `release_date` (`YYYY-MM-DD`, or
   null in a build without one) and `old` (true more than six months after it); the text of an
   old one adds "This PenDevo is from 12 May 2026, over 6 months old. pendevo update --check
   looks for a newer one." `pendevo update --check` ends with "This PenDevo is from 12 May
   2026." (", over 6 months old." once old) and has the same two fields in `--json`.
6. **Only when there is something to update to** (owner, 2026-12-06). The notice and the
   command's "over 6 months old" text never ask to update when there is nothing to update
   to. They show only while the build is old AND no update check (the daily automatic one,
   Check for updates or `pendevo update --check`) has worked in the last 30 days with the
   answer "this is the newest release". That answer is kept in `update-check.json` with the
   version it was for (an update or a rollback forgets it). When a check found a newer
   release (one not skipped), the update UI already shows it, so the notice is not shown
   either and `pendevo version` names the release instead. `old` in `--json` stays the
   plain age; `up_to_date_checked` (true when a check in the last 30 days found this
   PenDevo to be the newest) is added to `pendevo version --json` and `pendevo update
   --check --json`, which also carries `up_to_date_checked_ms`. `pendevo update --check`
   that just found nothing newer ends with "This PenDevo is from 12 May 2026." without
   "over 6 months old".

## AZ. Database starts that take long (2.1t, 1.1 Services strip; roadmap 36.10)

1. **The wait.** MySQL, MariaDB, PostgreSQL and MongoDB wait for their port and their first
   answer as long as the server process is alive, up to 20 minutes (a crash recovery or a big
   buffer pool on a hard disk can take ten). A process that ends is Crashed as before, with its
   log. When the 20 minutes run out PenDevo stops the server and the instance is **Stopped**,
   never Crashed; the error toast says "mysql-8.4 did not start. MySQL mysql-8.4 took longer
   than 20 minutes to start, so PenDevo stopped it. See …\mysql-error.log." The
   `pendevo` command keeps its status words (`stopped`), and its failure text is the same
   message.
2. **The time spent (2.1t).** While an instance is Initializing, Starting or Restarting, the
   tag beside its title shows the time spent: `Starting · 2:31` (the warning tag as before);
   the tooltip of its line in the list says `127.0.0.1:3307 · starting 2:31`, and its chip on
   the Services strip `MySQL 8.4 · starting 2:31` (preview `strip-starting`). The time counts
   every second. The tray keeps `· starting` without the time.
3. **The last log line (2.1t).** After 10 s, a line under the address shows the last line the
   server's log (`mysql-error.log`, `postgresql.log`, `mongod.log`) got since the start, as
   written, in mono 12 px `ink2`, one line cut with "…" (the whole line on hover). Lines from
   before the start are never shown.
4. **Stop at any moment.** Stop (red outline) works while the instance is Initializing,
   Starting or Restarting: the server process is stopped at once (its clean stop command, then
   the kill) and nothing is left running; a data folder that is being made is finished first
   and the server is then not started. The instance shows Stopping, then Stopped, with no
   error. Restart, Config and Root password stay grey until it runs.
5. **Projects that start with it** wait for it as long as it is coming up, with their usual
   "Waiting for mysql-8.4…" line and time (1.1m); its own 20-minute limit ends the wait with
   its message. The wait's own safety limit is 30 minutes.
6. **Redis and Meilisearch (roadmap 36.11)** start the same way: a Redis loading a big
   `dump.rdb` or append-only file (it answers `-LOADING` until done) and a Meilisearch opening
   a big index wait up to 20 minutes while alive, with the same tag, chip, last log line
   (`redis.log`, `meilisearch.log`), Stop and "took longer than 20 minutes" message. Their rows
   look as in 2.1t; no new screen. A Meilisearch restore (`--import-dump`) keeps its own limit.

## BA. The project check: the "This project needs a look" band, its dialog and the row mark (1.1t, 1.3o, 1.3p, 1.3pb; roadmap 37.3)

1. **What it is.** PenDevo reads a project's folder and tells what needs a look and where (the
   checks of roadmap 37.1: the folder gone or empty, a folder that now looks like another kind
   of project, the web root or index file, PHP or Node.js not fitting `composer.json`,
   `engines.node` or `.nvmrc`, a config file pointing at a port or database PenDevo does not
   have, `vendor/` or `node_modules/` missing, `package.json`, the framework or the start
   script gone, another package manager's lockfile, and the port a timed-out app listens on).
   PenDevo only **reports**: there are no fix buttons and nothing is changed in the folder or
   the project. A hint may name a command the user can run ("Run pendevo composer install").
   A problem never blocks Start, Stop or any other action. The database user named in a
   config file is not checked: PenDevo does not read the users of a database server.
2. **When it is checked.** When PenDevo opens, on Start, when a watched file changes or the
   folder goes away (`package.json`, `composer.json`, the lockfiles, `.htaccess`, `.env`,
   `wp-config.php`, `configuration.php`, `.nvmrc`, `artisan`; folders such as `vendor/` are
   not watched and are seen on the next of the other checks), when
   the project page opens, when the PenDevo window gets focus back (so a fix made in a terminal
   or an editor shows on return), after the project's settings change and after a database
   instance's list is read. There is no constant scanning. The band, the dialog and the mark follow the
   last check: when it finds nothing, they go away by themselves.
3. **The band (1.3o).** On the project page, "This project needs a look" is **one line** under
   the header and under the other header bands (the share bar, the "No HTTP answer" band, the
   "Changed elsewhere" band), above the tabs. It has the size of the "No HTTP answer" band
   (1.3m): 32 pt high, the page's 32 pt margins, 12 pt above the tabs, radius 8, `warn_box`
   background and `warn_text` text, 12 regular. It shows on every tab. From the left: a
   warning triangle icon (14 pt, outline), "This project needs a look" (12 SemiBold), " · ",
   the first problem's line, and " (+N more)" when there are more problems (N counts the other
   problems; notes are not counted): "This project needs a look · The web root has no index
   file (+3 more)". A line too long for the band is cut with "…". On the right, 4 pt from the
   band's edge, a small **Details** button (24 pt high, 12 regular, like the share bar's
   buttons) opens the dialog (item 4). The band has no close button: it goes away when the
   next check no longer finds a problem.
4. **The dialog (1.3p).** Details opens the modal "<project> needs a look" ("crm-laravel needs
   a look"; "<project> · Good to know" when there are only notes, item 6) in the shared dialog
   frame (520 pt wide, the title bar with its ✕, the body, the
   footer; the page behind is dimmed). The body lists every problem, 12 pt apart, in the order
   the check returns them. Each problem has an amber triangle (`warn`, 14 pt, the row mark's
   icon) and beside it:
   - the problem's line (13 Medium, `ink`): "PHP 8.4.15 does not fit composer.json";
   - what was found, in mono 12 (`ink2`): `config.platform.php 8.2.27`;
   - the hint when there is one (12 regular, `ink2`) after an arrow: "→ Pick a PHP that fits
     in Project settings". A hint that starts with "Run " shows the command after it in mono:
     "→ Run `pendevo composer install`". Other hints are plain text.
   Lines wrap; nothing is cut. **The list has a height limit:** the body (with its 16 pt top
   and bottom padding) is at most 260 pt high; a longer list scrolls inside it with the usual
   scroll bar, while the title bar and the footer stay (1.3p shows four problems over the
   limit: the database problem's found line wraps to two lines). When the window is too low even for that, the shared frame's rule applies and the
   body gets smaller. The footer has a short `muted` line on the left, "PenDevo checks again
   when these files change.", and **Close** on the right; Close, ✕ and Esc close the dialog.
   There are no fix buttons. The dialog follows the checks while it is open: a fixed problem
   leaves the list, and when nothing is left the dialog closes by itself.
5. **Notes (1.3pb).** A note is something worth knowing that PenDevo or the project deals with
   (`node_modules/` missing: the packages are installed on the next start; WordPress not set up
   yet). In the dialog, notes come under the problems after a thin line (1 pt, `#EFEEE8`, 12 pt
   above and below), in `muted` grey with an info icon (14 pt, outline) in place of the
   triangle: the line in 12 regular, what was found in mono 12, the hint as for problems.
   1.3pb shows shop-next with one problem and one note; its band names the problem only
   ("This project needs a look · package-lock.json is npm's lockfile, but the project installs
   with yarn").
6. **Only notes.** A project with notes and no problems shows the same one-line band in grey:
   `subtle` background, `ink2` text, an info icon in place of the triangle, "Good to know"
   (12 SemiBold), " · ", the first note's line and " (+N more)" for the other notes, and the
   same Details button, which opens the dialog with only the notes (no line above them). That
   dialog is titled "<project> · Good to know" ("landing-nuxt · Good to know"; owner decision
   2026-12-07, roadmap 37.6); its footer is unchanged. It gets no row mark (item 7). (Previews
   in roadmap 37.4 and 37.6: `1.3-good-to-know` and `1.3-good-to-know-dialog`; no design file.)
7. **The row mark (1.1t).** A project with at least one problem gets a small amber mark right
   after its name on the Projects row, before the domain: an amber triangle (`warn`, 14 pt)
   with a white "!", on an 18 pt `warn_box` square (radius 4). It shows in every status. Its
   tooltip is "Needs a look: <the first problem's line> (+N more)", where N counts the other
   problems (notes are not counted) and "(+N more)" is left out when there is one problem:
   "Needs a look: The web root has no index file (+3 more)". Clicking the mark opens the
   project page **with the dialog open** (1.3p); clicking the name opens the page as before,
   with the band only. A project with problems does not open its row by itself, and the row's
   own warnings (crashed, waiting, stale `public/hot`, no HTTP answer) stay as they are. The
   port line of a start that timed out (`start_port`) shows in the band and the dialog only:
   the row already has its "No HTTP answer" warning, so that problem alone gives no mark.
8. **The `pendevo` command** (roadmap 37.5) gets the same list: `problems` in
   `pendevo describe --json` (code, severity, text, found, hint) and a "Needs a look" part in
   its text, and `pendevo start` prints them when the project does not come up.

## BB. URL rewriting on Nginx: the Proxy tab row (1.3q, 1.3qb, 1.3qc; roadmap 37.7)

1. **What it is.** A PHP project on Nginx answers a URL that is not a file or folder in one of
   two ways: it sends it to `index.php` (the front controller every PHP framework and CMS uses
   for pretty URLs) or it gives 404. The project setting **URL rewriting** picks the way:
   **Auto** (the default), **Send to index.php** or **Files only**. Auto picks Send to
   index.php when the folder looks like Laravel, WordPress, Joomla, Drupal, Symfony or
   CodeIgniter (by their marker files), or when the web root's `.htaccess` has a `RewriteRule`
   to `index.php`; when the folder shows neither, a project made from the Laravel, WordPress
   or Joomla template still picks Send to index.php (reason "Laravel template", "WordPress
   template" or "Joomla template"); otherwise Files only. Project files from before 37.7 load
   as Auto; before 37.7 only the Laravel, WordPress and Joomla templates sent to
   `index.php`, so the template fallback keeps every project's behaviour.
2. **Auto follows the folder.** A change to `.htaccess`, `composer.json`, `artisan` or the
   other watched files of the project folder reads the folder again, as do the window getting
   focus, opening the project page and Start. The web root itself (`public/`) is not watched
   (roadmap 39.7: a watch inside the project folder kept Windows from renaming it or moving it
   to the Recycle Bin), so its `.htaccess` is read at those moments. When Auto's pick changes
   while the project runs, PenDevo writes the project's `nginx.conf` again and reloads its
   Nginx (`nginx -s reload`): php-cgi keeps running and there is no toast; a reload that fails
   shows a warning toast ("<project>: Nginx did not take the new URL rewriting. …"). A stopped
   project gets the new pick at its next start.
3. **The row (1.3q).** On the project page's **Proxy** tab, under Read timeout, in the same
   card and row layout (label column 150 pt, the `changed` chip and Undo on the right): the
   label "URL rewriting", then the segmented control used by Behaviour's "Run app processes
   in" (30 pt high, `accent` fill on the chosen part): **Auto · Send to index.php · Files
   only**. Under it, 12 regular `ink2`: "Now: **Send to index.php** · Laravel detected" (the
   mode in SemiBold), the mode in effect and why: "Laravel detected", ".htaccess sends to
   index.php", "Laravel template", "Auto found no front controller", or "set for this
   project" for a fixed choice. Under that a `muted` line explains the chosen part. Auto: "A URL that is not a file
   or folder goes to `index.php`, as frameworks and CMSs need for pretty URLs. Auto follows
   the folder and changes by itself when it does." (with "gives 404" in place of "goes to
   `index.php` …" while Auto's pick is Files only); Send to index.php: the same first
   sentence, then "Kept when the folder changes."; Files only: "A URL that is not a file or
   folder gives 404. Kept when the folder changes." The tab's subtitle becomes "How the Web
   proxy and the project's web server answer requests." The row is shown for PHP projects
   only; the Proxy tab of a Node.js or Bun project keeps Read timeout alone.
4. **Changing it (1.3qb).** 1.3qb shows a repo cloned from GitHub where Auto found no front
   controller, with Send to index.php picked and not saved yet: the row has the `changed` chip
   and Undo, the tab "1 changed", and the footer "1 unsaved change · saving restarts Nginx for
   this project only; php-cgi keeps running". Saving restarts only the project's Nginx (its
   config changed); a stopped project only saves.
5. **Apache (1.3qc).** Apache reads the project's `.htaccess` itself (mod_rewrite is loaded and
   `AllowOverride All` is set), so on an Apache project the row has no control: "Apache reads
   .htaccess" in 13 regular `muted`, and under it, 12 regular `disabled`: "The choice of Auto,
   Send to index.php or Files only is for Nginx." The saved setting is kept and applies when
   the project moves to Nginx.
6. **The `pendevo` command.** `pendevo describe` has the line "URL rewriting  Send to
   index.php (Auto: Laravel detected)" (or "Files only (set for this project)", "Apache reads
   .htaccess"), and `--json` gives `url_rewriting` with `setting`, `mode` (`front-controller`,
   `files-only`, or `htaccess` on Apache) and `reason`; null for Node.js and Bun.
   `pendevo config --url-rewriting auto|front-controller|files-only` sets it (`index-php`
   works too), as Save does; `pendevo config` prints it.

## BC. Parked folders: Settings, the New tag and Delete (1.1u, 1.6b, 1.6c, 1.6d, 4.1l; roadmap 39.3)

1. **What it is.** Every direct subfolder of a parked folder is a project named after the
   folder (roadmap 39, rules of 2026-12-07): a folder made by hand or by `git clone` shows up
   in Projects by itself. It is only registered; nothing starts and no database is made. The
   projects folder is parked by default.
2. **Settings › General › Parked folders (4.1l).** A group of its own right under General (the
   group with the Projects folder field), in the usual card. Under the title, a `muted` 12
   line: "Every subfolder of a parked folder is a project named after the folder, so a folder
   you make or clone there shows up in Projects by itself. Nothing starts and no database is
   made. Subfolders whose name starts with `_` or `.` are skipped." (`_` and `.` in mono).
   Then a list in a bordered box (radius 8, `line` border, rows parted by `divider`), one row
   per parked folder, the projects folder first:
   - **The projects folder row**: a checkbox (on: `park_projects_folder`; tooltip "Park the
     projects folder"), a folder icon (16, `muted`), the path in mono 13 `ink`, the grey tag
     "Projects folder" (the New tag's shape in `chip` and `ink2`), and on the right, 12
     `muted`, how many projects the folder holds ("8 projects", "1 project", "No projects
     yet"). It has no Remove: the checkbox turns it off. Turned off, the path and the tag show
     in `disabled` and the count reads "Not parked". The path follows the Projects folder
     field.
   - **Every other folder** (`parked_folders`): the same row without the checkbox (its space
     kept so the paths line up), the count, and a small **Remove** button (24 pt, 12).
   - **Skipped subfolders** (the snapshot's `parked.skipped`) are listed under their folder,
     indented to the path, in 12 regular `muted`: the subfolder's name in mono `ink2`, then
     the core's reason as it is: "tools · Nothing PenDevo can run yet: no composer.json, PHP
     files, package.json or HTML files. It is added once it has them."; "rust-cli · PenDevo
     does not run this kind of project: Rust (Cargo.toml)." A note wraps; nothing is cut. It
     goes away when the next look no longer skips the folder.
   - **Numbered projects** (owner, 2026-12-07): a subfolder whose name or domain another
     project has is not skipped; it is registered as `<name>-2` (then `-3`, …) so the name and
     its domain stay matched, and keeps that name. Under its folder, in the same style as a
     skipped note, the subfolder's name and the reason: "api · Named api-2: api is used by
     `D:\PenDevo\www\api`" (a taken domain reads "Named api-2: api.localhost is used by shop
     (alias)"). The note stays as long as the project is there.

   Under the box: **+ Add folder** (a normal button; it opens the Windows folder picker) and a
   `muted` 12 line "Removing a folder keeps the projects found in it." The checkbox, Add folder
   and Remove are edits of the Settings form like any other field: the tab's dot, Reset and
   Save apply; the count and notes of a folder show once it is saved and looked at. Add folder
   refuses what `pendevo park` refuses (a drive root, PenDevo's own folder or data folder, a
   folder inside a project's folder) and a folder already in the list, with a red line under
   the list.
3. **The New tag (1.1u).** A project the parked scan registered and the owner has not
   touched yet (`ProjectView::is_new()`) gets a small **New** tag right after its name on the
   Projects row, before the domain, in the Shared tag's style (18 pt high, radius 4,
   `primary_tint` background, `primary_dark` text, 11 Medium). Its tooltip is "Found in
   <parked folder> · New until you open or start it" (the folder in mono); a numbered project
   adds a second line with the reason, "Named api-2: api is used by `D:\PenDevo\www\api`".
   Opening its page, starting it (row, page, tray or CLI) or changing it (any save) clears it
   (owner, 2026-12-07). A project made with New project or `pendevo create` is never New, even
   inside a parked folder. When the project also needs a look (design updates BA), the amber
   mark comes after the New tag.
4. **Delete of a project in a parked folder (1.6b).** The project is its folder (roadmap
   39.6), so the dialog is titled "Delete <name>?" and says: "The project **<name>** is its
   folder in the parked folder `<parked folder>`, so deleting it moves the code folder to the
   Recycle Bin. Restore the folder from there and PenDevo picks it up again as a project." The
   Deleted box starts with "Code folder `www\<name>`, to the Recycle Bin", then the project
   settings, the proxy route, the generated config and the logs, as in 1.6. The Kept box says
   "All databases, also the linked **MySQL 8.4** (manage them in Databases)", naming every
   instance the project starts with (Start with); without linked instances it stays "All
   databases (manage them in Databases)". There is **no typed name**: the folder can be
   restored. The red button is **Move to Recycle Bin**. A running project is stopped first:
   "It is running, so it is stopped first." is added to the text and the button keeps its
   label. A code folder another project uses too is kept: the dialog then has 1.6d's boxes
   with 1.6b's title and the button "Delete".
5. **When the Recycle Bin refuses (1.6c).** The dialog stays open while the folder moves (the
   button shows a spinner, Cancel is greyed). When the core reports `code_removal`
   Refused(reason), nothing was deleted and the dialog changes in place: an amber box
   (`warn_box`, `warn_text`, 12, warning icon) "**The Recycle Bin refused the code folder.**
   <the reason, first letter in capitals>. Nothing was deleted." with the core's reason text,
   for example "the Recycle Bin cannot take it (it is too large for the Recycle Bin, or the
   Recycle Bin of this drive deletes files at once)" or "D:\ is on a network drive, which has
   no Recycle Bin"; then "Delete permanently removes the code folder `<full path>` for good.
   It cannot be restored."; the Deleted box says "Code folder `www\<name>`, for good"; the
   Kept box is unchanged; then "Type <name> to confirm" with the field (as in 1.6) and the red
   **Delete permanently** button, which works once the name is typed. Opening Delete again on
   a project whose last delete was refused opens this variant at once. A move that failed for
   another reason (a file in use) closes the dialog and shows the core's error toast, as other
   failed actions do.
6. **Delete of a project outside parked folders (1.6d).** Titled "Remove <name> from
   PenDevo?": "This removes **<name>** from PenDevo. Its code folder `<path>` is not in a
   parked folder, so it stays where it is." The Deleted box lists the project settings, the
   proxy route, the generated config and the logs; the Kept box the code folder and "All
   databases (manage them in Databases)". There is **no typed name**: none of the user's work
   goes. The red button is **Remove from PenDevo**. 1.6 (typed name, "Stop and delete") is
   replaced by 1.6b to 1.6d.

## BD. The connection strip on the instance page (2.1c, 2.1cb, 2.1cm, 2.1cr, 2.1cs, 2.1ct; roadmap 37.9)

1. **Why.** The connection box (the connection string with Copy, Adminer, HeidiSQL, Compass,
   the 127.0.0.1 hint, the Adminer download and Install HeidiSQL) sat under Databases, Users
   and Backups, so reaching it took a long scroll (owner, 2026-12-07). It becomes a compact
   strip right under the header, outside the scrolling frame, so it is always in view. It
   replaces the connection box of 2.1, 2.1x, 2.1p, 2.1m, 2.1mb, 2.1s and 2.1sb (and of
   design updates AI.6 and AO.5); where those files still show the box, this section wins.
2. **The header.** The info line under the title loses the address (the strip shows it):
   "Server 8.4.11 · 88 MB · 3 databases · `data\mysql-8.4`", one line cut with "…".
   **Start when PenDevo opens** moves to the right end of that line. A long start's log line
   (design updates AZ) still shows under it.
3. **The strip.** A white card (radius 10, `line` border), 12 pt under the info line and 12 pt
   above the frame of the cards; padding 7 pt top and bottom, 14 left, 10 right; one line 28
   pt high. On the left, 12 pt: the address `127.0.0.1:<port>` in mono `ink`, then for the
   SQL engines and MongoDB " · " (`muted`) and the login in bold `ink` (the user of the first
   database, or on MongoDB without authentication its first database), then an info mark (a
   15 pt circled i, `muted`). Its tooltip (330 pt wide) has the masked connection URL in mono
   and "Connect to 127.0.0.1, not localhost: on Windows localhost can try IPv6 first, where
   the server does not listen." in `ink2`. On the right, small buttons (28 pt):
   - **MySQL, MariaDB, PostgreSQL:** Copy URL (the URL with the password), **Adminer**
     (tooltip "Opens Adminer at adminer.<suffix>, signed in as this user", with the current
     domain suffix, so `adminer.localhost` by default (roadmap 34.5); "Adminer ↓" with
     the download tooltip before Adminer is installed) and **HeidiSQL** (tooltip "Opens
     HeidiSQL with this connection"), or **Install HeidiSQL** (tooltip "Opens the HeidiSQL
     download page") when HeidiSQL is missing. Adminer and HeidiSQL need a running instance
     ("Start the instance first").
   - **MongoDB:** Copy URL, then the 12 pt link **Get Compass ↗** when Compass is missing; its
     tooltip holds the old line "Browse your data with MongoDB Compass, MongoDB's free app."
     and the download page in mono. With Compass installed the link reads **Open in
     Compass**; for MongoDB older than 7.0 the strip says "Compass needs MongoDB 7.0 or
     newer." in `muted` 12.
   - **Redis:** Copy URL and, with a password, **Copy password** (it moved here from the Keys
     card). The Keys card says "Redis keeps keys, not databases and users. Projects connect
     with the address and password above." (without a password: "… with the address above;
     there is no password. Set one in Config.").
   - **Meilisearch:** Copy URL, **Copy .env** (its tooltip is the Laravel Scout lines with the
     key masked), **Copy key** while the master key is on (tooltip "Projects send this key
     (MEILISEARCH_KEY in Copy .env); the dashboard asks for it once.") and **Open dashboard
     ↗**. With the master key off, a "Master key off" chip (22 pt, `warn_box`, `warn_text`
     12) follows the info mark; its tooltip is the old paragraph "Master key off: anyone on
     this computer can read and change every index without a key; nothing else can (it
     listens on 127.0.0.1 only). Turn it on in Config." (a tooltip cannot hold a link; Config
     is in the header).
   - No Copy .env on the SQL and MongoDB strips: each database row has its own (owner's
     choice).
4. **Adminer downloading (2.1cb).** Adminer ↓ is greyed ("Adminer is downloading; it opens
   when the download ends.") and the strip grows by a second line, 20 pt high, 6 pt under the
   first, at the right: a spinner, "Downloading Adminer · 60%" in `muted` 12 and Cancel.
5. **The scrolling frame** keeps Databases, Users and Backups (Redis: Keys; Meilisearch:
   Indexes and Backups); nothing follows the last card.

## BE. Import as a user of the database (2.7, 2.7b, 2.7e, 2.7f; roadmap 34.4, owner 2026-12-07)

For MySQL, MariaDB and PostgreSQL (MongoDB is unchanged). A dump from someone else must only reach
the target database, so Import and Restore no longer run as `root`, `postgres` or `pendevo_admin`.

1. **Import as** (2.7e). A second row under Into database / Instance: an **Import as** list on the
   left, in the Into database column, and at its right a grey 12 pt note: "The dump runs as this
   user, so it reaches only what the user can open. The user owns the imported tables, views and
   triggers." The list holds the users of the instance whose access names the chosen database.
   Never listed: `root`, `postgres`, `pendevo_admin`, and users with access to all databases. With
   one user it is chosen; with more, the first by name. Changing Into database refreshes the list.
2. **No user** (2.7f). When no user can be listed, the list gives way to a grey box (`paper`
   fill, `line` border) reading "No user can open shop", with **+ Create user** beside it, which
   opens Create user (2.4) with that database ticked; once it is made, the dialog lists it. Under
   the row a grey box (`paper`, 12 pt): "A dump runs as a user of shop, so it cannot change other
   databases or this computer. Create a user with access to shop first. Users with access to all
   databases cannot import." Import is greyed, tooltip "Create a user for shop first".
3. **Restore** (2.7b) works the same way.
4. **What runs.** The client signs in as the chosen user with its stored password (PenDevo keeps
   every user's password with DPAPI); no temporary login is made. PostgreSQL: the input starts
   with `\restrict <random key>` and the dump's own `\restrict` / `\unrestrict` lines are
   skipped. MySQL/MariaDB: `DEFINER=...` in the dump is changed to the chosen user, so views,
   triggers and routines import. The client process may not start other programs (Job Object).
5. **CLI.** `pendevo db import` and `pendevo db restore` take `--user <name>`. Without it, the
   only eligible user is used; with none or several, the command fails and names the users, or
   says that a user must be created first.
6. **Extensions** (PostgreSQL). An import cannot create an extension that is not trusted (for
   example PostGIS); the error says to create it first as `postgres` (Adminer, psql), then import
   again. Trusted ones (`pgcrypto`, `uuid-ossp`, `hstore`, `citext`) still work.

## BF. Shares and local services (no screen change; roadmap 34.6, owner 2026-12-07)

A share is meant to be seen, so only light guards were added; nothing changes in how a site or a
developer's tools behave locally.

1. **Dot files on a share.** A share route answers 404 for every path with a segment that starts
   with a dot (`/.env`, `/.git/config`, `/sub/.env`, also written as `/%2eenv`), except
   `.well-known`. Local routes, `vendor/`, manifests, dumps and Apache folder listings are
   unchanged.
2. **Next.js listens on 127.0.0.1.** New Next.js projects start with
   `npm run dev -- -p {port} -H 127.0.0.1` (Bun: `bun run dev -p {port} -H 127.0.0.1`). A saved
   command that is still exactly the old default is changed when PenDevo opens; an edited command
   is left alone. To try a project on a phone over the LAN, share it.
3. **Adminer opens only from PenDevo.** It answers only `adminer.<suffix>`, `adminer.localhost`
   and `127.0.0.1:<port>` / `localhost:<port>` (its own port, used while the proxy is off). The
   address PenDevo opens carries a one-time token that sets an HttpOnly, SameSite=Strict cookie
   and sends the browser on to the same address without it. Without the cookie Adminer shows only
   "Open Adminer from PenDevo (Databases › Adminer)." The cookie's value changes every time
   Adminer starts and is never logged. Adminer signs in only to PenDevo's own instances
   (`127.0.0.1:<instance port>`), where an empty password is accepted as before; other servers
   are refused before Adminer connects.
4. **A project's web server checks the name.** A PHP project's Nginx or Apache answers a request
   straight to its port only for the project's names and aliases (with their `.localhost`
   twins), `127.0.0.1` and `localhost`; other names get 403. Requests through the Web proxy keep
   working for every name it routes (shares included): the proxy sends a key (`X-PenDevo-Proxy`,
   kept in `<data>\proxy\backend.key`) that the web server checks and never passes on to PHP.
   Node.js dev servers and Mailpit are unchanged.

## BG. Meilisearch key on by default, the Copy key menu and the key-on notice (2.1cu, 2.2, 2.8s; roadmap 34.7)

The master key is now on for every Meilisearch instance (security review M4): with it off, any web
page open in the browser could read and delete the indexes.

1. **New instances** start with the master key on; Add instance (2.2) and Config (2.8s) say so.
   The switch in Config stays, so the owner can still turn it off.
2. **Existing instances** with the key off turn it on at their first start after the update. A
   toast says once per instance, with an amber dot: "Meilisearch 1.59 now needs a key. Copy .env
   again for the projects that use it." with a **Copy .env** button (it copies the instance's
   lines, as the strip's Copy .env does). An instance whose owner turns the key off again later
   gets no new notice.
3. **Copy key menu** (2.1cu). Copy key on the connection strip becomes a menu button
   **Copy key ▾**, the same size, with two items, each a bold name and a grey 12 pt line:
   **Master key** "For server code and the dashboard (MEILISEARCH_KEY in Copy .env). Keep it out
   of front-end code." and **Search key** "Can only search. For front-end code (InstantSearch,
   meilisearch-js); it may be public." Choosing one copies it and shows the usual copied toast
   ("Master key copied." / "Search key copied."). The menu is 330 pt wide, opens under the
   button, right edge 120 pt past it. Five separate buttons do not fit the strip at 1100 pt.
4. **Search key** is Meilisearch's own "Default Search API Key", read from `GET /keys` with the
   master key when the menu opens (no storage). When it cannot be read (the instance is stopped,
   or the key was deleted in the dashboard), the item is greyed with "Start the instance first"
   or "Meilisearch has no default search key; make one in the dashboard."
5. While the key is off (the owner turned it off), the strip keeps the "Master key off" chip
   (section BD) and has no Copy key button, as before.

## BH. A CA limited to the project names, and reserved suffixes only (4.1m, 4.1n, 4.3; roadmap 34.9)

Security review M6, L1, L3, L4. The PenDevo CA could sign the name of any website; a stolen key
could then fake a bank or a mail site on this PC.

1. **Name limits.** A new CA carries critical name constraints: it signs only names under the
   domain suffix and under `.localhost` (the twins of section I). It is valid **3 years** (was
   10); the warning of section AX still starts 90 days before the end.
2. **Renew once (4.1m).** A CA made before this change has no limits. While local HTTPS is on,
   the Valid until line of section AX gives way to an amber line: "This CA can sign the name of
   any website. Renew it once so it signs only .test and .localhost names. Windows asks twice;
   HTTPS keeps working until then." with the blue **Renew**. Renew is the flow of section AX
   (dialog 4.3, two Windows prompts). The same text comes once as a toast at the first start
   after the update, with an **Open Settings** button that opens Web and domains. Nothing is
   renewed without the user.
3. **Dialog 4.3** says "three years" where it said ten (the success toast gives the new date).
4. **Changing the suffix makes a new CA.** While local HTTPS is on, the "Change the domain
   suffix" dialog gets one more line above its buttons: "Local HTTPS: PenDevo makes a new CA for
   .test. Windows asks twice: to add it and to remove the old one." Change suffix then runs the
   Renew flow after the move; a No keeps HTTPS on the old CA, which does not cover the new
   suffix (the HTTPS state line says so, in amber, with Renew).
5. **Reserved suffixes only (4.1n).** The Domain suffix field accepts `.test`, `.localhost`,
   `.example`, `.invalid`, `.internal`, `.local` and `.home.arpa`. Anything else gets a red
   border and a red 12 pt line in place of the grey hint: "<suffix> is a real top-level domain:
   browsers would go to the internet for it. Use .test, .localhost, .example, .invalid,
   .internal, .local or .home.arpa." (for a name that is not a top-level domain at all: "<suffix>
   is not kept for local use. Use …"). Save stays greyed. The `pendevo` command refuses it with
   the same words.
6. **A suffix saved before** that is not in the list keeps working, with the same line in amber
   instead of red, and no red border; it can be kept, and the new CA includes it.
7. **`ca.pem` must match the key.** At start and before Set up HTTPS or Renew, PenDevo checks
   that `ca.pem` holds the public key of the protected key in `ca.json`. When they differ, HTTPS
   is not served and the state line reads, in red: "The CA files do not match. Remove local
   HTTPS and set it up again." Nothing is added to Windows.
8. **As built (roadmap 34.9).** Where BH left a detail open:
   - Dialog 4.3 never named a number of years, so its text is unchanged; the new CA's three
     years show in the success toast (section AX's "ten years" is now three).
   - The amber line of a CA that does not cover the suffix (item 4) reads: "This CA does not
     sign .example names, so browsers warn on them; .localhost names still work. Renew it for
     .example. Windows asks twice." with the blue Renew. Project certificates hold only the
     names the CA signs, so the `.localhost` twins keep working over HTTPS meanwhile.
   - Change suffix runs Renew only when HTTPS is on and the CA does not already sign names
     under the new suffix (going back to `.localhost`, which every CA covers, needs no new CA); a CA
     without limits is renewed too.
   - Set up HTTPS with a saved CA that Windows does not trust yet makes a new CA in its place
     when that CA has no limits or does not cover the suffix (no extra Windows prompt).
   - The once-only toast of item 2 is a warning that fades like the others; `ca.json` notes
     that it was shown. The amber Settings line stays until Renew.
   - With CA files that do not match, Set up HTTPS is greyed and Remove deletes the files
     (Windows asks only if the certificate in `ca.pem` is in its store).
   - A refused suffix also marks the Web and domains tab with the red dot; the message beside
     Reset leaves it out while that tab is open (the red line says it) and names it on the
     other tabs. Any other wrong form of the suffix (dots, characters) shows the same way.
   - The `pendevo` command has no command that changes the suffix; the core refuses a Save
     with the same words. The "real top-level domain" words come from a built-in list of the
     country codes and common generic domains; a real one missing there gets the "not kept
     for local use" words, and is refused all the same.
   - `.home.arpa` names split on the whole suffix (`shop.home.arpa` has the twin
     `shop.localhost`).

## BI. Windows hardening: the pendevo pipe and the DNS rule by hand (4.1o, 5.1p, 5.1q; roadmap 34.10)

Security review M2, M10, L5, L6. Only the items below change what the user sees; the rest of
34.10 (full System32 paths, DLL search limits, project tools by full path) has no screen.

1. **The pendevo command checks who answers.** Before it sends anything, `pendevo` checks that
   the program serving its pipe runs as the same Windows user. When it does not, nothing is sent
   and the command stops with: "Another Windows account (<account>) serves the pipe the pendevo
   command uses, not your PenDevo. Nothing was sent. Sign that account out or restart Windows,
   then start PenDevo again." (`<account>` reads "an unknown account" when Windows does not
   say.) It does not start PenDevo in that case. `--json` gives the same text with the usual
   "cannot reach PenDevo" exit code.
2. **The app says when it cannot serve the pipe (5.1p, 5.1q).** On the Terminal PATH page the
   PenDevo command row shows why, whether its switch is on or off (the command in PenDevo's own
   folder uses the same pipe), in place of the Copy AI rules box:
   - **Another Windows account holds the pipe (5.1p):** the New terminals run column shows a red
     **Cannot reach PenDevo** chip above the path, and under the row a red box (as the
     "System PATH wins" box): "Another Windows account (<account>) opened the pipe the
     `pendevo` command talks to before PenDevo started. The command refuses to talk to it, so it
     cannot reach this PenDevo. Sign that account out or restart Windows, then click Try
     again." with a 28 px **Try again** button. At start the same case also shows one error
     toast: "Another Windows account holds the pipe of the pendevo command, so the command
     cannot reach PenDevo." with an **Open Terminal PATH** button.
   - **Another PenDevo of the same user answers (5.1q):** an amber **Reaches another PenDevo**
     chip and an amber box (`warn_box`, `warn_text`): "Another PenDevo of yours answers the
     `pendevo` command: <its pendevo.exe>. The command works on that one, not on this one. Close
     it, then click Try again." with **Try again**. No toast: the user started that copy.
   - **Try again** tries to open the pipe again; when it works the row goes back to 5.1h, and
     when it does not the box stays with its text read again. The app also tries again by itself
     each time the Terminal PATH page opens.
3. **The DNS rule by hand (4.1o).** PenDevo no longer writes a `.reg` file: Set up runs
   `reg.exe add` (by its System32 path) for each value under one Windows prompt. The by-hand
   text under the buttons becomes "Or paste these lines into Command Prompt (cmd) opened as
   administrator; each line runs in turn:" and the command shows one line per step in a grey
   inset (`subtle`, radius 6, 8 x 10 padding, 11 px mono, wraps): `set K=<the rule's key>`, one
   `reg.exe add "%K%" /v <value> ...` line per value, then `sc.exe control Dnscache paramchange`.
   **Copy** copies the lines with a line break after the last one, so a paste runs them all.
   The rule's values do not change. Remove from system PATH also uses `reg.exe add` and shows
   no new text.
   **Replaced (owner, 2026-12-08):** the by-hand text and its Copy button are removed. Pasted
   into PowerShell the lines failed (`set` and `%K%` are cmd only), and the list was hard to
   follow; Set up and Remove are enough. The DNS block ends with the buttons and "One Windows
   prompt." (4.1o as redrawn). `DnsView` no longer carries the commands.
4. **A moved PenDevo folder (owner, 2026-12-08).** At start, when the user PATH holds PenDevo
   entries of another place (`<old root>\data\path\...` folders that no longer exist, found by
   PenDevo's own folder names under `data\path`) and a slot is set or the PenDevo command is on,
   PenDevo puts the entries of the current folder in their place, keeps the rest of PATH as it
   is, and shows one info toast: "Terminal PATH now points to the new PenDevo folder. Reopen
   terminals and editors." Entries of a PenDevo folder that still exists (another copy) are
   left alone. No screen change.
5. **Project commands (L6; owner, 2026-12-08: the lighter choice).** The commands PenDevo
   writes itself (install steps such as `composer install` and `npm install`, ticked
   `package.json` scripts run as `npm run` / `bun run`) call the tool by its full path in
   PenDevo's folders, so a `npm.cmd` or `composer.bat` in the project folder never runs in its
   place. A **Custom process** the user typed runs as before: cmd still looks in the project
   folder first, so `start-worker.bat` by its bare name keeps working. No screen change.
6. **As built (roadmap 34.10, 1630c76).** 4.1o keeps the existing rule state line ("Windows
   rule: missing. *.test does not resolve until it is set up." in `error_text`) instead of the
   amber line drawn in the design. A PenDevo of the same user started as administrator counts
   as another account (5.1p), since its pipe is not one the user's own programs can trust. The
   CLI's `--json` error kind for a foreign pipe is `unreachable`.

## BJ. Secrets hidden in the `pendevo` command (no screen change; roadmap 34.11, security review L10)

1. **Hidden by default.** `pendevo describe` and `pendevo db create` show every password and key
   as `••••••` (the mask PenDevo shows before Copy): the password field, the password inside
   the connection URL, and in `db create` the secret values of the `.env` lines (keys ending in
   `PASSWORD`, `KEY`, `SECRET` or `TOKEN`, and the password in URL values such as
   `DATABASE_URL`). The text output then ends with "Passwords are hidden. Add --show-secrets to
   print them." **`--show-secrets`** prints them as before. It goes with these two commands
   only.
2. **`--json`.** The field names stay the same. A hidden password is the mask text; a password
   that does not exist stays `null`; URLs and `env_lines` carry the mask where the password was.
   Both results get `"secrets_hidden"`: `true` unless `--show-secrets` was given. The help of
   both commands and `pendevo help --json` list the option and the field.
3. **Not affected.** `db create --write-env` still writes the real password into the project's
   `.env`; the app's Copy .env, Copy URL and Copy key buttons copy the real values; the pipe
   answer itself is unchanged (the command hides the values before it prints them).
4. **AI rules** (`pendevo help ai`, Copy AI rules) gain one item: secrets are hidden, `.env`
   logins go in with `db create --write-env`, and `--show-secrets` is only for when the tool
   really needs a password itself, which it must not repeat in its answer.

## BK. Start order on a slow disk (no screen change; roadmap 40.1)

1. **Order.** When PenDevo opens (and after an update) the Web proxy and Mailpit start first;
   the database and other instances then start one at a time; the projects start together once
   the last instance runs, failed or ran out of time. An instance or project that waits for its
   turn shows as **Starting**, with the same row, chip and Stop button as a real start; no new
   text.
2. **Start and Stop while waiting.** Start of a waiting item starts it now; Stop takes it out
   of the order and it shows Stopped. Closing PenDevo clears the order.
3. **Longer waits.** The proxy, Mailpit and a project's php-cgi and web server stay Starting
   while their process is alive, up to 5 minutes, instead of failing after 10 to 15 s. A process
   that exits still fails at once. Stop of the proxy or Mailpit during a start now ends it.

## BL. Start a stopped project on its first visit (6.1, 6.1b, 6.1c; roadmap 40.3)

The owner asked for this on 2026-12-08: opening the link of a stopped project in the browser
starts it, so a project does not have to start when PenDevo opens. Start with PenDevo stays.

1. **What starts it.** Only a page load through the Web proxy: a GET whose `Sec-Fetch-Mode` is
   `navigate` (a typed URL, a link, a reload). Images, `fetch`, websockets (dev servers that
   keep reconnecting their hot reload after Stop) and requests through a share tunnel never start
   a project; they get the plain 502 as today. Projects reached on their port only
   (`127.0.0.1:3001`) are not started either.
2. **The start page** (6.1) replaces `pendevo-stopped.html`. It shows the PenDevo logo, whose
   pen rocks while an ink line draws under it (CSS only, no script library), the title
   "Starting <domain>", and one row per part the project needs, in start order: linked
   database instances, PHP, the web server, the Node or Bun dev server, and last "Open
   https://<domain>". Each row has its state: Running (green tick), Starting with its time
   (spinner), Waiting (grey ring). The footer has the PenDevo mark and the time since the start.
   The page asks PenDevo for the states about once a second.
3. **Ready** (6.1c): every row ticked, "<domain> is ready", "Opening it now…"; the page loads
   the original URL straight away.
4. **Failed** (6.1b): the failed row gets a red cross and Failed, the rows after it "Not
   started", the pen stops, and the last log lines of the failed part show in a dark log box
   with **Try again**, which starts the project again, as Start in PenDevo does: what still runs
   (a linked database instance) stays and shows its tick at once, the parts that stopped with the
   failure start again in order. A reload (F5) does the same, since it is a page load. Nothing is
   tried again by itself.
5. **A project in the start order** (BK) that is opened by its link starts at once, as Start
   does.
6. **Who can start.** Only the Web proxy asks PenDevo to start a project, with the proxy key of
   roadmap 34.6; a page cannot ask PenDevo directly. The start page itself only shows states and
   holds no secret.
7. **Stopped PenDevo or proxy.** When the Web proxy does not run, nothing answers the link; the
   user guide says so. When PenDevo closes, the proxy stops with it, as today.
8. **Fonts.** The page uses the system fonts, not the app's Noto fonts: Segoe UI and Consolas on Windows, San Francisco and SF Mono or Menlo on macOS (for a later macOS build; the page itself has nothing Windows-only), so nothing but the HTML (about 10 KB) goes into the exe. Rows update in place (no redraw of the list), so a spinner keeps turning.
9. **Start also opens the browser** (1.1v, 1.3r; owner, replaces a separate Open button
   that made Start and Open side by side unclear). Pressing **Start** on a Stopped project, in
   its row or the project page header, starts it and opens `https://<domain>` in the browser at
   once, where the start page (6.1) shows the progress and then the project. Start's tooltip:
   "Starts the project and opens https://<domain>". No new button.
   - It opens the browser only for that click (and Restart on a Crashed project, item 14):
     Start with PenDevo, the start order (BK), Restart on a running project, a restart after
     saving settings, Restart on crash and the `pendevo` command never open it.
   - It does not open it when the Web proxy does not run or is not installed (the tooltip is then
     "Starts the project"), nor for a project that runs in a terminal window.
   - Every project has a domain through the Web proxy, Custom process ones too, so nothing else
     decides it. A Custom project that never answers HTTP stays on the start page's last row;
     Stop it or open the project another way.
   - No option for it (owner): Start on a Stopped project always opens the browser when the
     Web proxy runs.
   - Running keeps its buttons; Starting and Crashed change in item 14. A project started from the browser goes
     Stopped → Starting → Running in the app as with Start, with no mark of how it started.
     Opening the link of a Starting project shows the start page with the progress so far and
     starts nothing more; a Crashed one starts again, as Restart does.
10. **The domain is a link** (1.1w, 1.3s; owner). The domain next to a project's name in the
    list, and the domain in the project page's status line, open `https://<domain>` in the
    browser on a click. Hovered, the text turns blue (`primary`) and underlined, the pointer is a
    hand, and the tooltip says "Open https://<domain>" for a running project or "Opens
    https://<domain> and starts the project" for a Stopped or Crashed one, whose start page
    (6.1) then starts it. Only the domain text reacts, so a click on the name still opens the
    project page. When the Web proxy does not run the domain stays plain grey text with the
    tooltip "The Web proxy is stopped" and does nothing. A project that runs in a terminal window
    opens its domain as Open does.
11. **Long names, domains and folders** (1.3t). In the list the domain keeps its ellipsis as
    today; the visible part is the link and the tooltip has the full URL; when the column leaves
    it under about 20 points it is hidden, with no link. In the project page header the name ends
    in an ellipsis, the domain in the status line ends in an ellipsis at 280 points at most, and
    the folder is cut in the middle to fit what is left (`D:\Clients\…portal-staging`), with
    the full path as its tooltip; the status line never runs under the header buttons.12. **Shared instances on the start page** (6.1d; owner). A linked instance row always shows
    the instance's real state, whoever started it: another project, the start order (BK) or
    the user. The page's states come from the engine's snapshot, not from who began the start,
    so two tabs of two projects that share `mysql84` show the same `mysql84` row and time.
    - Running: a green tick at once; a project whose instance already runs goes straight to its
      own parts.
    - Starting: a spinner, with the time since that instance's start began, not since the page
      opened. The project waits for that same start and asks for no second one.
    - Stopping: the state reads "Stopping, then starts"; the row then goes on to Starting.
    - Failed or out of time: a red cross and Failed with the instance's last log lines in the log
      box; the project's own parts show "Not started", and every project that waited on it ends
      Crashed with "mysql84 did not start". The subtitle then reads "Its database `<instance>`
      did not start. Fix the cause, then try again. PenDevo shows the full log on the Databases
      page." (6.1d).
13. **Plain http too.** The start page also works on plain http on a suffix other than
    localhost (`http://shop.test` with local HTTPS off), where browsers send no `Sec-Fetch-*`
    headers: there a GET that accepts HTML and is no websocket counts as a page load, and the
    page's requests must carry an `Origin` equal to the project's own address (only the status
    may come without one). Requests that do carry `Sec-Fetch-*` headers keep the rules of item 1.
14. **Open while Starting, Restart opens the browser** (1.1x, 1.1y, 1.3u; owner, roadmap 40.5).
    A user who closed the browser during a start had no button to open it again.
    - A Starting project's row has the buttons of a Running one: **Open · Stop · ···** (was
      View log · Stop · ···), so nothing moves when it turns Running. Open opens
      `https://<domain>`, where the start page (6.1) shows the progress so far and starts
      nothing more; its tooltip reads "Open https://<domain> to follow the start". The row's
      View log goes: the expanded row keeps a View log per process, and the project page's
      Logs tab has the full log. The project page header of a Starting project already has
      Open · Stop · ··· (1.3l), unchanged.
    - **Restart on a Crashed project**, in its row (1.1y) and the project page header (1.3u),
      starts it again and opens `https://<domain>` at once, as Start does (item 9); tooltip
      "Restarts the project and opens https://<domain>". The Crashed row keeps View log ·
      Restart · ···.
    - Both follow item 9's limits: only while the Web proxy runs (otherwise Open is hidden on
      a Starting row, which keeps Stop · ···, and Restart's tooltip is "Restarts the project"),
      never for a project that runs in a terminal window, and no option for it.
    - In the app a Starting row reads **Open · Stop · terminal · Share (disabled) · ···**:
      Share is greyed out in the place it has on a Running row, with the tooltip "Share once
      the project runs", so Open, Stop and the terminal icon do not move when the project
      turns Running (owner).
15. **The start page shows at once** (6.1; owner, roadmap 40.6). Windows refuses a connect to
    a closed 127.0.0.1 port only after about 2 s, so the start page used to show 2 s after a
    stopped project's link was opened.
    - Every project route with the start page waits at most 300 ms for the project's port
      (`proxy_connect_timeout 300ms` in its `location /`); a port that listens answers within
      a few milliseconds, so a running project is not affected. The 504 of that timeout gets
      the start page as the 502 does (`error_page 502 504`); a request that is no page load
      (item 1) gets a plain 502 for both, as a closed port gives. Share routes and the Adminer
      route have no start page and keep nginx's default.
    - Only a page load whose backend never took the connection gets the start page. A backend
      that took it and then failed keeps nginx's own answer for every request: 504 after its
      read timeout (a running project's slow page), else 502; neither carries
      `X-PenDevo-Fallback`.
    - The start page has its own address, `https://<domain>/__pendevo/starting`, which the Web
      proxy serves straight from the page's file, never asking the project's port, so it shows
      at once. Opened there, the page goes to `https://<domain>/` when the project is ready
      (instead of loading itself again); the reload loop guard counts both. Starting the
      project, the states, the failure and Try again are as in items 2 to 4.
    - In the app, what follows a start opens that address: Start on a Stopped project (item
      9), Restart on a Crashed one and Open on a Starting one, in the row and the project page
      header (item 14), and the domain link of a Stopped, Crashed or Starting project (item
      10). Open and the domain link of a Running project open the plain address. Tooltips keep
      showing `https://<domain>`, never the internal path.
    - Only while the Web proxy runs with the start page (PenDevo's wake listener runs);
      otherwise the plain address, as before.
    - Both start page answers carry `X-PenDevo-Fallback: start page`, so `pendevo start`'s
      HTTP check never takes the start page as the project's own answer.

## BM. New domains and aliases end in the suffix or `.localhost` (project page General tab; roadmap 34.13, security review L3)

The General tab has no design screen; this is the only change to it.

1. A domain or alias a project gains must end in the suffix set in Settings › Web and domains
   or in `.localhost`: other names never reach PenDevo and get no certificate. The Domain
   field and the New project and Duplicate dialogs add the suffix themselves, so in practice
   only the Aliases field can break the rule.
2. Under the Aliases field a red line (12 px, the error text colour, 6 px above the grey note)
   says which name and why, for example "shop.example must end in .test or .localhost: other
   names never reach PenDevo and get no certificate." Save (or Save and restart) stays greyed
   out, and the footer note shows the same text in red instead of the list of changes, so the
   reason is visible from every tab.
3. Names the saved project already has are not checked: a project saved before this rule
   loads, runs and can still be edited and saved as long as those names stay. The core
   refuses the same names on create, save and duplicate, so the `pendevo` command gets the
   same message.

## BN. Create user and Edit access on PostgreSQL (2.4p, 2.4pa, 2.5p; roadmap 34.13)

Approved by the owner on 2026-12-09. On a PostgreSQL instance the two dialogs say what PenDevo
really runs there, instead of the MySQL text; MySQL, MariaDB and MongoDB keep theirs.

1. Create user (2.4p), some databases ticked: the note reads "Runs `CREATE ROLE <user> LOGIN`,
   then in `<db>`: `GRANT ALL ON DATABASE` and `GRANT ALL` on its `public` schema, tables and
   sequences. Unticking a database later runs `REVOKE`." Several databases are listed as "in
   `a`, `b`:"; with none ticked it reads ", with no databases yet" as on MySQL. Before a name is
   typed the role shows as `…`.
2. Create user (2.4pa), All databases ticked: "Runs `CREATE ROLE <user> LOGIN`, then
   `ALTER ROLE <user> CREATEDB` and `GRANT pg_read_all_data, pg_write_all_data`, and in every
   database `GRANT ALL ON DATABASE` and on its `public` schema. The user reads and writes every
   database and can create new ones, but is not a superuser."
3. Edit access (2.5p): the grey line under the user name reads "Role that can sign in ·
   password stored encrypted" (no hosts on PostgreSQL). The On save box lists every statement
   `psql` runs, the `\connect` lines and the final `\connect "postgres"` included, exactly as
   the core builds them for the instance's databases.

## BO. Aliases on the project page get the suffix (project page General tab; roadmap 41.3)

The General tab has no design screen. Changes BM item 1: the Aliases field now reads names
as New project does.

1. Each alias typed without the suffix set in Settings gets it (`www` becomes `www.test`);
   one ending in the suffix or in `.localhost` is kept; every alias is lowercased. The
   Domain field follows the same rule (roadmap 41.1: a typed `x.localhost` stays
   `x.localhost`).
2. An alias the saved project already has is kept exactly as saved, so an older alias on
   another suffix is not changed by editing the field (BM item 3 still applies to it).
3. The grey note under the field reads "Other names for the same project, separated by
   commas. A name typed without the suffix gets it, as the domain does."

## BP. One import default for the app and `pendevo db import` (no screen change; roadmap 41.4)

Owner, 2026-12-09. The Import dialog (2.7) keeps its defaults: "Back up first" and "Drop all
tables" both ticked, the only mode with every safety layer (backup, file check, trial load,
put-back; AS). The `pendevo` command now starts from the same default:

1. `pendevo db import <name> <file>` backs the database up, drops every table (collections on
   MongoDB) and loads the file, so it needs `--yes` like `db drop` and `db restore`. Without
   it nothing is changed, exit code 2, and the message names both `--yes` and `--append`.
2. `--append` imports on top of the tables without dropping them (the old default of the
   command) and needs no `--yes`; `--quick` does not go with it.
3. `--drop-tables` is still accepted and changes nothing, so older scripts keep working;
   `--no-backup` and `--quick` are unchanged.
4. The help of `db import`, `db`, the `--yes` line of `pendevo help` and the Copy AI rules text
   say the same.

## BQ. Edits made at the same time (2.7bg, project page, Settings, Edit access; roadmap 42.4)

Owner, 2026-12-09. Every save carries the copy it was made from; PenDevo refuses a save made
from an older copy instead of putting back what changed elsewhere meanwhile.

1. Project page: when Save is refused because the project changed elsewhere, the edits stay
   unsaved in the form and the "changed elsewhere" band (AU) lists the other change; the
   refusal shows as a notice. Nothing else on the page changes.
2. Settings: the same; a refused Save keeps its edits (no reset after 5 s any more) and the
   band lists the other change.
3. Edit access (2.5): when the user's access changes elsewhere while the dialog is open, the
   ticks the user did not touch follow the new access, so Save changes never revokes a grant
   made meanwhile. Save changes made from an older access is refused with a notice.
4. Delete user closes by itself when the user is gone; Drop database and Delete user of a
   database or user that is gone change nothing and say so in a notice.
5. Import opened by Restore (2.7b) keeps the backup Restore picked. When that file is gone
   (2.7bg, a preview variant with no design file), the "A PenDevo backup" card stays chosen
   and reads "`<file>` · deleted or moved since"; Import is greyed with "`<file>` is gone, so
   it cannot be restored. Pick a backup on the Backups card." left of the buttons. It never
   takes another backup in its place.

## BR. Confirmations (2.9, 2.7br, 4.4; roadmap 42.6)

Owner, 2026-12-09. Every action that removes or replaces something asks first, in the app and
in the `pendevo` command alike.

1. **Remove instance** (2.9): under "Backups in … are kept." a label "Type mysql-8.4 to
   confirm" and a field (mono, as in Drop database). Delete (Stop and delete) stays greyed
   until the instance's name is typed exactly. Cancel or ✕ forgets what was typed.
2. **Restore** (2.7br, a preview variant with no design file): Import opened by Restore asks in
   the red box also when "Drop all tables" is unticked. The box then reads "The backup is
   loaded on top of what is in `shop` now; nothing is dropped first." and "A backup is made
   first, so you can restore it."; the red button is **Back up and restore**, with Go back
   beside it. With the box ticked it is the AM box as before.
3. **Disconnect Cloudflare** (4.4, a new dialog with no design file): Disconnect in Settings ›
   Web and domains › Sharing opens "Disconnect Cloudflare" (480 wide): "This deletes the
   tunnel `pendevo-desktop` from your Cloudflare account and stops sharing on `example.com`.",
   then the shares that end ("shop-api stops being shared.", or "No project is shared on your
   domain now."), then in grey "Quick links keep working. To share on your domain again, click
   Connect Cloudflare and log in." Buttons: Cancel and a red **Disconnect**. The dialog closes
   by itself when Cloudflare is no longer connected.
4. **The command**: `pendevo poweroff` needs `--yes` (without it nothing stops, exit code 2,
   as `delete`). `pendevo update --yes` does not install a release the user skipped in
   Settings: it stops with error kind refused and names the command that does,
   `pendevo update --yes <version>`. The check `--yes` runs itself keeps the skip;
   `pendevo update --check` shows the skipped release again, as Check for updates does.

## BS. Databases, the app and the command alike (2.7rp; roadmap 42.7)

Owner, 2026-12-09. The Databases page and `pendevo db` give the same answers.

1. **Running projects** (2.7rp, a preview variant with no design file): Drop database and the
   Import question (the red box of AM, and Restore) show a yellow box above it when a running
   project starts with the instance: "shop-api is running and starts with mysql-8.4, so it
   may be using shop. Stop it first when it writes to shop." With several projects: "a, b and
   c are running and start with …, so they may be using …". `pendevo db drop/import/restore`
   warn about the same projects.
2. **The Import file box** takes full paths only: a relative path greys Import with "Give the
   full path of the file, such as C:\dumps\shop.sql, or pick it with Browse."
3. **The command**: `pendevo db create` makes a user named after the database by default, as
   Create database does (`--no-user` skips it); `db restore` refuses a backup file of another
   database; `--user` on MongoDB is refused; mapped collations come back as a warning, as the
   Import dialog shows them; `list` and `describe` show the URL Copy URL gives (the Redis
   password masked), and `describe` adds per database the user and URL of Copy URL;
   `pendevo stop` of an instance that is starting stops it at once, as Stop does.

## BT. Projects, the app and the command alike (1.4, 1.3c; roadmap 42.8)

Owner, 2026-12-09. New project, the project page and `pendevo create/config/share` give the
same answers. No layout changes; only texts and choices.

1. **Existing folder** (1.4): a typed folder names the project, as a picked one does. The
   Runtime follows the folder until the user picks one: Bun for a `bun.lock`, Node.js for a
   `package.json` without PHP, PHP otherwise. Create stays greyed, with the reason left of the
   buttons in red, for "Pick the folder that holds the project's code." (the suggested folder
   does not exist), "That folder does not exist.", "That folder has nothing PenDevo can run:
   …" and "That folder holds a project PenDevo does not run: Python (requirements.txt). …".
   "That folder belongs to the project …" now ignores case and a trailing backslash.
2. **Project page** (1.3c): a Laravel project's Node.js list has no None. Save refuses a new
   backend or app port another program uses: "Port 8090 is used by another program. Pick
   another port.", in the save's notice as other refusals.
3. **The command**: `pendevo config --domain` on a WordPress site that keeps its address in the
   database adds WP_HOME and WP_SITEURL to wp-config.php as the ticked box does
   (`--keep-site-address` leaves it); `--web-server nginx` without a version takes the
   installed build the project page picks and never downloads; `pendevo share` without
   `--host` shares on the connected Cloudflare domain at the hostname the Share dialog starts
   with (`--quick` for a quick link).

## BU. System, the app and the command alike (1.3d, 1.3e, 3.1; roadmap 42.9)

Owner, 2026-12-09. No layout changes.

1. **Clear view** (1.3e) and **Clear** on the Logs tab (1.3d) empty the panel only. The lines
   stay in PenDevo's memory, so `pendevo logs` still shows them; new lines show as they come.
   The panel remembers the clear while it is open, also across its tabs.
2. **Services** (3.1): a service that waits for its turn shows the tag Waiting (amber, as
   Starting) with a blue dot, instead of Stopped.
3. **The command**: `start/stop/restart --all` skip a project started from a terminal (stop,
   restart) or without a start command (start, restart) and say "Skipped <name>: …" under
   the table; a wait that runs out is error kind still_running. `components install php`
   brings the CA bundle along when there is none, a version with x64 and x86 builds gets x64,
   and the first Nginx starts the Web proxy, as Install in the app does. "Install it on the
   Components page" messages also name the `pendevo components install …` command.
   `pendevo update --check` with a skipped newer release says "PenDevo 0.2.0 runs now.
   PenDevo 0.3.0 is newer, but it was skipped in Settings …" instead of calling 0.2.0 the
   newest.

## BV. No automatic backup before a drop (2.1dd; roadmap 42.6a)

Owner, 2026-12-09: the user is responsible for their data. This replaces what section AS says
about Drop database (the free-space check for its backup, the backup made first, the drop toast
naming that backup) and the earlier lines that say a drop backs up first (L.5, AI.5, AJ.2).

1. **Drop database** (2.1dd, a preview variant with no design file) makes no backup. The dialog
   reads "This deletes **shop** and all its tables (MongoDB: collections). This cannot be
   undone: PenDevo makes no backup first. To keep a copy, cancel and use the **Back up**
   button on its row." The typed name stays, and the red button is **Drop** (not "Back up and drop"). While
   it runs the row shows Dropping… and the task "Dropping shop on mysql-8.4", without Cancel;
   a database a running project uses is still refused on MySQL and MariaDB. The toast reads
   "Dropped shop."
2. **`pendevo db drop`** makes no backup either: the result's `backup` is null, `undo` is
   empty, and the message reads "Dropped shop from mysql-8.4. No backup was made." It still
   needs `--yes`. It never had a flag to skip the backup; `--no-backup` stays a usage error
   (exit code 2) that says a drop makes no backup and names `pendevo db backup` for a copy.
3. **Remove instance** (2.9) makes no backup; its backups folder is kept as before.
4. **Import with "Drop all tables first" and Restore keep their backup**, made first, checked,
   and put back when the load fails (AS for them is unchanged). Backups named "before drop"
   made earlier are still listed, restored and pruned as safety backups.

## BW. Fixes found while writing the user guide (1.1h, 1.3er, 1.4wp to 1.4ex, 2.1du, 2.1n, 2.2, 2.4, 2.5, 2.6r, 4.1w, tray; roadmap 23.7a)

Owner, 2026-12-09: the app is brought in line with the spec where the guide found it short.

1. **Folder warnings (4.1w, a preview variant).** The engine fills `Folders.warnings` (spec:
   "Folders live next to the exe by default"), for the data folder and the projects folder:
   inside OneDrive (below a folder named in the `OneDrive`, `OneDriveConsumer` or
   `OneDriveCommercial` environment variable, or a folder named `OneDrive` or
   `OneDrive - …`), Dropbox (a folder named `Dropbox` or `Dropbox (…)`) or Google Drive
   (`Google Drive` or `My Drive`); spaces in the path; characters other than plain ASCII; a
   path longer than 45 characters (the spec's "about 40" for `<root>` plus `\data` or `\www`).
   One line per problem, naming "the data folder", "the projects folder" or "the data and
   projects folders", each ending with the short path `D:\PenDevo\` as the fix, for example
   "The projects folder is inside OneDrive: sync locks node_modules and database files. Use a
   short path outside it, such as D:\PenDevo\." They are made again when the projects folder
   changes. Settings › General shows them under Projects folder in the warning colour (as
   before, now with something to show), and Copy diagnostics lists them. Nothing is blocked.
2. **The welcome line (1.1h).** The Projects footer shows "Welcome to PenDevo · data in
   D:\PenDevo\data, projects in D:\PenDevo\www" (grey dot) while there is no project and no
   notice yet, as the spec's 1.1h says; the first notice takes its place. The app draws it
   from the snapshot's folders, so the 1.1h fixture no longer carries it as a notice.
3. **The "high log rate" chip (1.3er, a preview variant).** The project Logs tab shows a small
   amber chip "high log rate" (`warn_box` fill, `warn_text` text) left of Follow while a
   shown source (the picked one, or any in All) got more than 2,000 lines in the last
   second (spec: "Rate hint"). Its tooltip: "This log gets more than 2,000 lines a second, so
   the view may skip some. The process is not slowed down and the log file keeps every line."
   The lines already in a file when its source opens do not count, and the chip goes after a
   quiet second. Nothing is throttled. The Service log dialog has no chip.
4. **The owner of a busy port.** A start that fails on "port N is in use" names the program
   that listens there: "port 3307 is in use by mysqld.exe (PID 7120)", or for PID 4
   (the System process) "port 80 is in use by Windows (HTTP.sys, PID 4): IIS or another
   Windows web service holds it; netsh http show servicestate lists them". A process left
   over from an earlier PenDevo session keeps its own text and Stop button. The Web proxy's
   toast then reads "The Web proxy did not start. Port 80 is in use by … Stop it, or pick
   another Web proxy port in Settings › Web and domains."
5. **Texts that said something old.**
   - Create user, Create user on PostgreSQL and Edit access (2.4, 2.4p, 2.4pa, 2.5, 2.5p): the
     grey line under Privileges is gone (CA).
   - The Databases page with no instance (2.1n, a preview variant): "Add a MySQL, MariaDB,
     PostgreSQL, MongoDB, Redis or Meilisearch instance. Each one has its own port and data
     folder." The box is 400 × 170.
   - Add database instance (2.2): every engine names the folder it really uses,
     `data\databases\<name>` (MySQL, MariaDB, PostgreSQL and Redis said `data\<name>`).
   - "Settings › Network" becomes "Settings › Ports and network" (the bad download proxy
     message, the `pendevo components` advice when a source cannot be read).
   - The `pendevo` help names the tab "Settings > New projects" (it said "Settings >
     Defaults"), and lists the error kinds `unreachable` (exit code 3) and
     `program_not_found` (exit code 1, `exec`).
   - `pendevo components rescan` counts in the singular for one: "Scanned bin: 20 usable
     builds, 1 folder needs attention."
6. **Old builds in Install component** follow the code: section G.7 now says what shows the
   box (a missing Visual C++ runtime, an x86 build, a PHP line past its end of life).
7. **Preview variants for the guide's pictures** (no design file; nothing changes in the
   app): New project with each template the guide shows, WordPress (`1.4wp`), Next.js
   (`1.4nx`), Nuxt (`1.4nu`), Vite (`1.4vi`) and Existing folder (`1.4ex`, a PHP folder that
   was already looked at); Delete user (`2.1du`); Root password with Recover root (`2.6r`);
   the Databases page with no instance (`2.1n`); and the tray menu (`tray`). The tray menu is
   a Windows menu that a screenshot of the window cannot show, so the preview draws the lines
   the core builds for it (`pendevo_core::tray::menu`) in the look of a Windows 11 menu at the
   bottom right of the window, with Projects open. Windows notifications get no preview: they
   are drawn by Windows. The Logs hint box (1.3d), the share bar on the project page (1.3n),
   2.7f and the Mailpit card (3.1, 3.1b) already had previews.

## BX. Live reload of PHP projects (1.3v, 1.3vb; roadmap 43)

Asked by the owner on 2026-12-11. When a file of a running PHP project changes, the open pages
of that project update by themselves: a stylesheet swaps in, anything else reloads the page.
The owner took every recommendation of roadmap 43's decisions on 2026-12-11.

1. **What changes do.** Only these files count, by name:
   - `.css`: the page swaps that stylesheet without a reload (item 9). Scroll, form input and
     open menus stay.
   - `.js`, `.php`, `.twig`, `.html`, `.ini` (Joomla language files), `theme.json`,
     `joomla.asset.json`: the page does a plain `location.reload()`. Never a soft reload or
     DOM morphing.
   - Anything else (`.scss`, `.map`, images, other `.json` …) does nothing: only the built
     `.css` matters, whoever built it.
   Changes are gathered until the folder has been quiet for 200 ms; the
   timer starts again at every change, and a batch is sent at the latest 2 s after its first
   change, so a build that writes for long still updates. One batch is one message. A batch
   with any reload file reloads the page once and swaps nothing. Many files written by one
   build give one update.
2. **Which projects.** PHP projects only; a Node.js or Bun project has no
   switch (its dev server has its own hot reload through the proxy). The switch is stored per
   project (`behaviour.live_reload`). Projects made before milestone 43 load with it off.
   New projects: on for WordPress, Joomla, and Blank or Existing folder on PHP; off for
   Laravel. `pendevo create` uses the same default.
3. **When it runs.** Only while the project runs (Running; not Starting, Stopped, Crashed or
   in a terminal), the switch is on, and the Web proxy and PenDevo's wake listener run. It
   works on every local domain of the project (its domain, aliases and their `.localhost`
   twins), over https and plain http. Never through a share: a share visitor's page never
   gets the script. Never on the paths of item 12 (admin pages by default; owner,
   2026-12-14, replacing "in admin pages too").
4. **Project page, Behaviour tab (1.3v, 1.3vb).** A PHP project's tab starts with the row
   **Live reload**; the subtitle reads "Live reload, how the app processes run and when the
   project starts." (Node.js and Bun projects keep "How the app processes run and when the
   project starts." and have no row.)
   - A switch with "Reload the open pages when files change". The row has the "changed" chip
     and Undo like the other rows.
   - Under it, while the saved setting is on, one status line with a dot: green "Watching the
     folder · connected to a browser" (at least one page is connected); grey "Watching the
     folder · no page open yet"; grey "Starts when the project runs" (not running); amber
     "The Web proxy is not running, so pages get no live reload". While the switch differs
     from the saved setting: grey "Starts watching the folder when you save" (switched on) or
     nothing (switched off). Off and saved: no status line.
   - A grey note: "A changed .css file swaps in without a reload; a changed .php, .js, .twig,
     .html or .ini file reloads the page. Only on this project's own domains, never through a
     share." (the file kinds in mono).
   - The watch script bar (item 5) and the hints (item 6) show under the note, only while the
     switch is on.
   - Footer: saving only this row on a running project reads "1 unsaved change · saving
     reloads the Web proxy; nothing restarts". Saving never restarts the project: the proxy
     route is written again and reloaded, and the watch starts or ends.
   - **Save button label (every tab of the project page; owner, 2026-12-11).** The button
     never reads "Save" when the save restarts something of the running (or starting)
     project. It reads "Save" only when every change is one that reaches no process and no
     server config: Live reload, Start this project, Start with and the proxy read timeout.
     Any other change reads "Save and restart", also where the core may find nothing to
     restart (overstating is fine, understating is not): a domain, alias or web root reaches
     the project's Nginx or Apache config, and on a Node.js or Bun project a non-`.localhost`
     name reaches the dev server's allowed hosts. A stopped project always reads "Save". The
     label and the footer text come from one list in the app (`SAVE_WITHOUT_RESTART_FIELDS`),
     so they never disagree. This wins over the "Save and restart" drawn in 1.3vb and older
     screens.
5. **The watch script (1.3v).** A PHP project whose `package.json` has a script `watch`, else a
   `dev` script whose command does not run `vite` (a Vite dev server is not a file builder),
   else a `start` script that runs `wp-scripts start`, and whose On start has no process that
   runs it, shows a blue bar: "package.json has a watch script. Add npm run watch to On start,
   so your CSS is built while <project> runs." with **Add to On start**. The command follows
   the package manager as the suggested start command does (`pnpm watch`, `yarn watch`); the
   text names the script ("a dev script", "a start script"). The button adds the process
   (named after the script, its output in the Logs tab) and the package install before
   start, saves, and says "<project> runs npm run watch from its next start." A project with
   no Node.js shows the bar without the button, ending "… Pick a Node.js version on the
   Runtime tab first." Laravel projects get no bar (milestone 29: the owner runs Vite
   himself). Nothing is added without the click.
6. **Hints that stop "I edited it but nothing changed".** Small, and only while the switch is
   on.
   - **Cache and minify plugins (1.3vb)**: an amber box on the Behaviour tab per find, from
     the folder when it is read (start, window focus, a watched file change):
     - WordPress, a folder in `wp-content/plugins`: `autoptimize` (Autoptimize), `wp-rocket`
       (WP Rocket), `litespeed-cache` (LiteSpeed Cache): "**Autoptimize is installed.** When
       it is active it sends its own copies of CSS and JS, and a change may not show. Turn it
       off while you work."
     - Joomla, `plugins/system/jchoptimize`: the same text with JCH Optimize.
     - Joomla, a `cache/page` folder with files in it: "**Page cache found.** The folder
       cache\page holds cached pages. While System - Page Cache is on, Joomla sends those
       copies and a change may not show. Turn it off while you work."
     `pendevo describe` lists the same texts (item 11).
   - **A stale .min.css.** After a batch, a changed `X.css` whose folder holds an older
     `X.min.css` gives a Warning notice once per file and PenDevo session: "blog-wp:
     style.css changed, but style.min.css next to it is older. A page that loads
     style.min.css shows no change: turn on debug, or build style.min.css too." In the page,
     a CSS change that matches no stylesheet while a stylesheet of the same name with `.min`
     is loaded writes to the browser console: "PenDevo live reload: style.css changed, but
     this page loads style.min.css. Turn on debug (WordPress: SCRIPT_DEBUG; Joomla: Debug
     System) or build style.min.css too."
   - **No stale CSS or JS from the browser cache.** While the switch is on, the proxy sends
     `Cache-Control: no-cache` for `.css` and `.js` answers of the project (other answers keep
     the backend's header), so a reload asks again (a 304 when nothing changed).
7. **The proxy route** of a PHP project with the switch on, only while the wake listener runs,
   only in the local route (never `<project>.share.conf`, never Adminer):
   - in `location /`: `proxy_set_header Accept-Encoding "";` (the backend does not compress,
     so Joomla's Gzip page compression turns itself off) and `sub_filter '</head>'
     '<script src="/__pendevo/live.js" defer></script></head>';` with `sub_filter_once on`
     and the default `sub_filter_types text/html`. The bundled Nginx is built
     `--with-http_sub_module`. The start page of a stopped project is not touched.
   - `location = /__pendevo/live`: to the wake listener like `^~ /__pendevo/`, plus
     `proxy_buffering off` and `proxy_read_timeout 1h`.
   - the `Cache-Control` rule of item 6 for `.css` and `.js`.
   A page the backend sends compressed anyway, or without `</head>`, gets no script and no
   live reload; nothing else changes. A page whose Content-Security-Policy refuses its own
   origin for scripts or connections gets none either (`script-src 'self'` works).
8. **The channel**, on the wake listener (BL) with its checks: proxy key, same-origin, no
   tunnel headers. A GET of `live.js` or `live` may come without `Origin`, as the status may.
   - `GET /__pendevo/live.js`: the client script (`text/javascript`, `Cache-Control:
     no-cache`, `X-Content-Type-Options: nosniff`).
   - `GET /__pendevo/live`: a Server-Sent Events stream with `retry: 2000`. First
     `event: hello` with `{"run": "<id>"}`, the id of the project's current run (empty while
     it does not run); then `event: change` with `{"css": ["/wp-content/themes/x/style.css"],
     "reload": false}` per batch; the same `hello` again when the project starts or stops; a
     comment line every 15 s; `event: off` when the switch is turned off (the page stops
     listening). The stream stays open while the project is stopped.
   - A changed file inside the web root maps to its URL path by removing the web root; a
     `.css` outside it (Laravel `resources/css`) maps to none, and the page fetches every
     stylesheet again.
   - At most 64 open streams in all; one more gets 503 and its page tries again after 30 s.
     Pages of the same origin in one browser share one stream (item 9).
   - A project with the switch off, or not on PHP: 404.
9. **In the page** (`live.js`):
   - **CSS swap.** For each changed path, the same-origin `<link rel=stylesheet>` whose URL
     path ends with it (whole path segments, the query ignored: WordPress `?ver=`, Joomla
     hashes) is cloned with `pdv=<time>` set in its query (the rest of the query text kept as
     written: `?ver=1&pdv=…`, `?abc&pdv=…`); the clone goes in right after it,
     and the old link is removed once the clone has loaded (or failed), so there is no flash.
     A listed path that matches no link (WordPress 6 puts small theme stylesheets inline as
     `<style id="…-inline-css">`) makes the page do one plain `location.reload()` instead
     (owner, 2026-12-11); a changed `X.css` while the page links `X.min.css`, or the other way
     round, does not count (item 6). A batch without
     paths (item 8) fetches every same-origin stylesheet again the same way.
   - **Reload** with `location.reload()`. A frame leaves the reload to the top page when that
     page is of the same origin.
   - **Restarts.** The page keeps the first non-empty run id it saw; a `hello` with another
     non-empty id (the project or PenDevo started again) reloads the page once. An empty id
     (the project stopped) only waits, so an open tab never starts a stopped project (the
     start page of BL never shows because of live reload). When the stream ends (PenDevo
     closed), the browser tries again every 2 s; after a 503 or 404 the page tries again
     after 30 s.
   - **Every tab updates.** Tabs of the same origin share one stream: one tab holds a Web
     Lock and the stream and passes each message on a BroadcastChannel; when it closes,
     another tab takes over. A browser without Web Locks opens a stream per tab. (Browsers
     allow 6 HTTP/1.1 connections per host; a stream per tab would stall page loads after
     the sixth tab.)
   - **Console.** One line when it first connects: "PenDevo live reload is on: CSS changes
     swap in, other changes reload the page.", and the `.min` line of item 6. Nothing on the
     page itself: no badge, no overlay.
10. **The watch.** One recursive watch (`notify`) on the project folder itself, never on a
    folder inside it (roadmap 39.7: Windows refuses to rename or move a folder while a folder
    inside it is watched). No scan of the tree at start (the owner runs PenDevo from an HDD).
    - Left out, at any depth: `node_modules`, `.git`, `vendor`, `.idea`, `.vscode`, `cache`,
      `tmp`, `logs`; from the project folder or the web root: `wp-content/uploads`,
      `wp-content/cache`, `administrator/cache`, `storage`,
      `bootstrap/cache`, `var` and `wp-content/upgrade`. A fixed list; the user cannot
      edit it.
    - Windows reporting a full buffer counts as "something changed": one reload after the
      quiet time.
    - **A file the page itself writes.** When the same file is in five reload batches in a
      row, each less than 2 s after the reload before, live reload leaves that file out until
      the project starts again, with a Warning notice: "Live reload now ignores
      wp-content/wflogs/config.php in blog-wp: it changes each time the page loads."
    - The watch starts when the project runs with the switch on, and ends on Stop, a crash,
      the switch turned off, and before the folder is moved, renamed or deleted (as the
      folder watch of milestone 39).
11. **The command.** `pendevo live [project]` prints the setting and its state;
    `pendevo live on|off [project]` changes it as the switch and Save do (a change made
    elsewhere meanwhile is refused, roadmap 42.4). Without a project: the project of the
    current folder. Texts: "Live reload is on for blog-wp: watching the folder, connected to
    a browser." / "Live reload is on for blog-wp: it starts when blog-wp runs." / "Live
    reload is off for blog-wp." On a Node.js or Bun project: "Live reload is for PHP
    projects; shop-next's dev server reloads its pages itself." (exit code 1). `--json`:
    `{"name", "live_reload", "state" (watching, waiting, no_proxy, off), "connected",
    "hints", "watch_script", "message"}`. `pendevo describe` and `pendevo config` show the
    same `live_reload` (describe also the `hints` and the `watch_script` of item 5). The AI
    rules say: with live reload on, an edited page updates by itself, so do not ask the user
    to reload; turn live reload on or off only when the user asked.
12. **No live reload on these paths (1.3v, 1.3vb; owner, 2026-12-14; roadmap 44).** A page in
    an admin area could reload while the user fills in a form, or while the admin itself
    writes plugin or extension files during an install or update. So each PHP project keeps a
    list of path prefixes whose pages get no script at all: no CSS swap, no reload.
    - Stored per project next to the switch. New projects and projects loaded without the
      list: WordPress `/wp-admin, /wp-login.php`; Joomla `/administrator`; Laravel, Blank
      and Existing folder empty. `pendevo create` uses the same default.
    - On the Behaviour tab, under the grey note and only while the switch is on: the label
      "No live reload on these paths", a one-line mono input (prefixes separated by commas,
      like Aliases), and the grey hint "Pages whose path starts with one of these get no live
      reload, so an admin page never reloads while you fill in a form. Separate with commas;
      add your own admin path, such as /admin." It has the "changed" chip and Undo with the
      row, and saving it is like saving the switch: the proxy reloads, nothing restarts (it
      joins `SAVE_WITHOUT_RESTART_FIELDS`).
    - A prefix matches whole path segments from the start of the URL path (`/admin` matches
      `/admin` and `/admin/users`, not `/administrator`); `/wp-login.php` matches that file.
      The query is ignored, the match ignores case (Windows serves `/WP-Admin` too), a
      trailing `/` is the same path, and `/` alone turns live reload off on every page. An
      entry must start with `/` and hold only letters, digits and `/ - _ . ~` (no `//`, no
      `..`, at most 200 characters); Save refuses any other with an error notice. The proxy leaves the `sub_filter` out for these paths, so the
      page is untouched; the stream and the `Cache-Control` rule stay as they are.
    - Front-end tabs still update when the admin writes files (an installed plugin reloads
      them once).
    - The command shows the list and never changes it (owner, 2026-12-14): `pendevo live`
      prints "No live reload on: /wp-admin, /wp-login.php" (or "none"), and its `--json`,
      `describe` and `config` give `"live_skip_paths": [...]`. To change it, the user opens
      the Behaviour tab; the AI rules say so.

## BY. Databases page: a red Remove instance button and the Copy menu of the strip (2.8, 2.8b, 2.8c, 2.1c, 2.1cr, 2.1cv, 2.1cw; owner, 2026-12-21)

1. **Remove instance is a red button (2.8, 2.8b, 2.8c, 2.8d, 2.8m, 2.8s).** In the footer of Instance config, the red text link at the bottom left becomes a danger button (the red filled button of 2.9's Delete) with the label "Remove instance", no ellipsis. It stays in the same place, still opens Remove instance (2.9) over the dialog, and the note ("Used on the next start." or "Saving restarts this instance.") stays next to it.
2. **Copy ▾ menu on the connection strip (2.1c, 2.1cb, 2.1cm, 2.1cr, 2.1cv, 2.1cw).** For MySQL, MariaDB, PostgreSQL, MongoDB and Redis, the Copy URL button of the strip (BD) becomes "Copy ▾". Its menu has the items below, each a bold name over a grey line, drawn like the Copy key menu of Meilisearch (BG.3). Only one menu is open at a time; a click on an item copies it and closes the menu, a click outside closes it.
   - **Address**: grey line 127.0.0.1:<port>; copies exactly that.
   - **URL**: grey line the masked URL (as the info mark's tooltip shows it); copies the real URL, with the password in clear, as Copy URL did.
   - **Password** (Redis with a password only): grey line ••••••; copies the password. The separate Copy password button of the Redis strip is gone.
3. The Meilisearch strip keeps Copy URL, Copy .env and Copy key ▾ (BD, BG). The project page's Connection details (1.3j) are not part of this change.
4. Preview screens: 2.1cv (MySQL) and 2.1cw (Redis with a password) show the menu open with its first item hovered.

## BZ. Databases page: instances by name, a plain address strip and a Copy menu per database (2.1i, 2.1ig, 2.1id, 2.1ir; owner, 2026-12-22)

It replaces AP.1's line, BD's login and info mark, and BY.2; where older 2.1 screens still show those, this section wins.

1. **Two lines per instance (2.1i, 2.1ig).** A line of the list is 42 px high: first the instance's own name (13 px, SemiBold on the selected line, cut with "…") with the port at the right in mono 12 px `muted`, and under it the engine and version ("MySQL 8.4") in 11 px `muted`. The status dot sits on the first line. The tooltip has the name in SemiBold, the engine and version, then the old mono line (`127.0.0.1:3310 · 5 databases`).
2. **The title of the page is the instance's name**, and the info line under it names the engine in place of "Server": "MySQL 8.4.11 · 88 MB · 3 databases · `data\databases\shop-db`". This holds for every engine, Meilisearch too.
3. **The strip shows only the address** for MySQL, MariaDB, PostgreSQL, MongoDB and Redis: `127.0.0.1:<port>`, with no login and no info mark. The Copy ▾ menu becomes one button, **Copy Address** (tooltip "Copies 127.0.0.1:3307"), which copies exactly that. Redis with a password also gets **Copy password** (2.1ir). Adminer, HeidiSQL and the Compass link stay and sign in as before; Adminer's tooltip names the user: "Opens Adminer at adminer.<suffix>, signed in as shop". The Meilisearch strip does not change.
4. **Copy ▾ on each database row (2.1id)** replaces the row's Copy URL and Copy .env, for the SQL engines and MongoDB. The menu is 300 px wide, right-aligned under the button, drawn like the Copy key menu (BG.3); it opens upward when there is no room below. Only one menu is open at a time; a click on an item copies it and closes the menu, a click outside closes it. The items, each a bold name over a grey line cut with "…":
   - **.env lines**: grey line the names of the lines ("DB_HOST, DB_PORT, DB_USER, …"), for MongoDB "For Laravel with mongodb/laravel-mongodb"; copies what Copy .env copied.
   - **URL**: grey line the masked URL; copies the real one.
   - a separator line, then **Database name**, **User** and **Password** (grey line ••••••), each copying that one value.
   The user is the first one that can open the database, as before. Password is left out when that user has none; User and Password are left out for MongoDB with authentication off.
5. The screens 2.1cv and 2.1cw (the strip's menu) are gone.
6. **Dialogs name an instance by its own name, where they said "MySQL 8.4"** (owner,
   2026-12-23): the instance dropdown of Create database, Create user and Edit access
   ("shop-db · :3307"); Instance beside Into database in Import; Instance config, whose first
   line reads only "Instance shop-db"; Reset password and Root password ("on shop-db"); the
   title of the server log ("shop-db log", its second line keeps the engine, version and
   port); the linked databases in Delete project; and the list of what still runs in Quit
   PenDevo? and the update confirmation. Used by on the Components page, and the hover of its
   greyed Remove, name the instance the same way ("blog, shop-db"). Where older screens still
   show the version, this section wins. Remove instance keeps the name with the version in brackets.
7. **The Services strip on the Projects page** (1.1, 1.1h; owner, 2026-12-23): an instance's
   chip shows its own name ("shop-db · :3307", "blog-db · stopped") instead of "MySQL 8.4";
   its tooltip gives the engine and version. When the chips do not all fit, a long name is cut
   with "…" and the tooltip starts with the full name. The Web proxy and Mailpit chips do not
   change. Where older screens show the version, this section wins.

## CA. Privileges is a highlighted line (2.4, 2.4p, 2.4pa, 2.5, 2.5p; owner, 2026-12-23)

In Create user and Edit access, Privileges is no longer a dropdown, because it had only one
choice and looked broken. Under the label "Privileges" stands a full-width box in
`primary_tint` (radius 8, padding 10 × 12) with one line, 13 px SemiBold in `primary_dark`:
"All privileges on the ticked databases", or on MongoDB "Read and write on the ticked
databases". The grey line under it is gone.

## CB. A new Web proxy port works at once (4.1c; owner, 2026-12-31)

Saving another HTTP port kept Nginx on the old one until it was stopped and started, while links
and checks already used the new one: a working site showed "No HTTP answer".

1. **Web proxy port**: saving another one restarts a proxy that runs. Projects and instances keep
   running. A stopped proxy stays stopped.
2. **HTTPS port**: saving another one reloads the proxy, as before.
3. **A port the running proxy cannot take is refused** and nothing is saved, so the proxy runs on:
   "The settings were not saved: port 8080 is in use by httpd.exe (PID 7120). Pick another Web
   proxy port." (or "HTTPS port", while HTTPS is on). While a project is shared the HTTP port
   cannot change, since its tunnel goes there: "The settings were not saved: a shared project uses
   Web proxy port 80. Stop sharing, then change the port."
4. **The wait for a project's first answer** (the app's Start and `pendevo start`) asks the HTTPS
   port too while HTTPS is on. In the app, a check that still goes on starts over when a port
   changes.
