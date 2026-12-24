# PenDevo MVP spec: a low-bug Rust process manager for Windows

Exported from the PenDevo MVP spec doc on claude.ai (the doc is the source; re-export after edits).

## Purpose and scope

The core is a Windows process supervisor: it downloads components (PHP, Apache, Nginx, MySQL, Redis, Node, Mailpit), generates per-project config, and starts, watches, restarts and stops each project's services on its own ports. Almost every serious bug in this kind of app lives in one place: the lifecycle of child processes under concurrency (user clicks, crashes, auto-restarts and shutdown happening at the same time). This document lists the rules that keep that part correct, plus the coding, testing and release habits around it.

Scope: Windows 10/11 x64 only, a Rust core and an egui desktop UI in one executable. Each rule is written so it can be turned into a code review checklist item or a test.

## MVP features

The MVP lets a developer on Windows download PHP, web servers, databases and Node, create Joomla, WordPress, Laravel or Next.js projects, and run each project on its own versions and ports. All UI text is in English.

**Components screen**

- Install and remove: PHP (all supported versions plus 7.4 and 8.0), Apache, Nginx, MySQL 8.4 and 8.0, Redis, Mailpit, Node.js, Bun, Composer, CA bundle (`cacert.pem`, installed with PHP). After the MVP: MariaDB, PostgreSQL, MongoDB, Meilisearch, Adminer, cloudflared and Git for Windows (design updates AN and AO).
- Version lists for PHP, Node, Redis, Mailpit and Bun refresh from their official sources; Apache, Nginx and MySQL use a built-in list that `catalog.extra.json` can extend.
- Download progress (bytes done and total) and clear errors when a download or unzip fails.

* **First run.** With no Nginx build installed, PenDevo first asks to install the Web proxy (dialog 0.1, design updates U): Install Nginx downloads the newest Nginx with progress and Cancel; Quit PenDevo warns that PenDevo cannot work without it and closes the app. Then, with nothing else installed, the Projects screen shows the empty state (hatching) with an **Install the basics** box: PHP (latest stable, NTS x64, with Composer), Node.js (latest LTS, with npm and corepack) and MySQL (latest 8.4, one instance created on :3307 after the download), none ticked, each with version, purpose and download size, the total, **Choose versions…** (opens Components) and, once something is ticked, **Install N components**. Downloads follow the Downloads rule (user action, HTTPS, SHA-256), run one after another with a progress bar per row, and can be cancelled at every step (download, checksum, unzip, check) without leaving a folder behind; a failed one shows Retry and does not stop the others. The box never comes back once anything but Nginx and the CA bundle is installed; the same components stay available in Components.
* **Missing runtime in New project.** When the chosen PHP, Node.js, Bun, Apache or Nginx version is not installed, the select shows "(download)" and Create project downloads it first, with progress in the dialog footer.

**Projects screen and project form**

- Create a project from a template: Blank (PHP, Node.js or Bun), Joomla (latest), WordPress (latest), Laravel (Composer), Next.js (`create-next-app`), Nuxt (`nuxi init`), Vite (React or Vue), or Existing folder (PHP or Node/Bun, detected from `composer.json`, `package.json` and the lockfiles).
- Per-project settings: domain and aliases, PHP or Node/Bun version, Apache or Nginx, backend port, web root, PHP overrides, environment variables and the project's commands (see Project commands and Project settings below).
- Ports assigned automatically and never shared between projects; a "Reassign port" action when one is taken.
- Open the site at `http://<name>.localhost` through the Web proxy (no hosts-file edit, no admin rights), or at `http://127.0.0.1:<backend port>` with Open by port; open the project folder, the Mailpit inbox and the log folder.
- Edit any project's settings in Project settings (saving restarts only that project's affected processes when it runs); delete a project (settings, generated config, proxy route and logs removed; code folder and all databases kept; a running project is stopped first).
- Each project row shows its URL, runtime versions, web server and processes.

  **Filter, search and sort** on the Projects screen:
  - Layout: **one list, no view switch.** Each project is a 44-point row (chevron, status dot, name and domain, runtime chip, server chip, status word, actions, ···) under a header row, about 9–10 projects at the minimum window size. The chevron opens a detail area below the row (process chips with Restart, the error line, a suggestion or a warning). Rows that have something to say open by themselves: Crashed, Starting, Not set up yet, Running in terminal, and any row with a warning. A row with nothing to show (a stopped PHP project) has no chevron, only an empty space of the same width so names line up. The open or closed state is remembered per project for the session. On a wide window the list adds columns instead of changing layout (see Growing with the window).
  - Status: All, Running, Crashed, Stopped, one at a time, each with a live count. Starting and Stopping count as Running so rows do not jump between tabs while they change.
  - Filter popup, any number of choices: Runtime (PHP, a specific PHP version, Node.js, Bun), Web server (Apache, Nginx), Template. Choices in the same group combine with OR, groups combine with AND, and the status and the search box (name and domain, case-insensitive) apply on top.
  - Active filters show in their own row **under the toolbar**, only while at least one filter is on (otherwise the row is hidden and the list moves up). Each choice is a chip "Group: value ×" (for example "Runtime: PHP ×"); × removes that choice. Chips wrap to at most two lines; if they need more, the rest collapse into a dashed "+N more" chip that opens the Filter popup. Clear all follows the chips, and "N of M shown" sits at the right end of the first line. The Filter button shows the number of active choices as a blue badge. A group with every choice ticked filters nothing, so its chips are dropped. When nothing matches, show the empty state (hatching) with "No projects match" and a Clear filters button.
  - Sort: Name, Status (crashed first, then running, starting, stopped), Last started.
  - Status, filters and sort are saved in settings and restored on the next launch. Counts and the list are computed from the core's snapshot each frame; filtering never changes what runs.
  - The filter popup follows the Popups and dropdowns rule: drawn above the list, closes on Esc or a click outside, never scrolls the list.

**Project commands (PHP and Node/Bun)**

Pressing Start runs the project's commands as well as its services. Each project has two command lists, prefilled by its template and edited in the On start commands dialog (from New project → Edit, or the project's ··· menu).

In the New project form the commands show as one **On start** summary line (for example "`composer install` if composer.json exists · no extra processes") with an **Edit** button. Edit opens the **On start commands** dialog: install steps as checkboxes, then the folder's `package.json` scripts as checkboxes (a ticked script runs as `npm run <name>`, or `bun run <name>` for Bun projects), plus **Custom process** for commands that are not scripts, such as `php artisan queue:work`. Scripts are read from `package.json` when the dialog opens; nothing is ticked unless the template or the user ticks it. The same dialog edits commands after the project is created. A `pendevo.toml` file in the project folder, so a team can commit its commands, is out of scope for the MVP.

**Project menu and Project settings**

The ··· button on each project row opens a menu: Open folder (Explorer), Open in editor (the editor set in Settings), Open terminal here (a console in the project folder with the project's PHP, Node or Bun and Composer first on `PATH`), Copy URL, Copy internal URL (http://127.0.0.1:\<backend port>, for calls from server-side code), Open by port, View logs, On start commands…, Project settings…, Reassign ports, and, after a separator in red, Delete project….

The **project page** is a full screen with a back button, the project name and a status line (state, domain, framework, folder), the project's main actions at the top right (Open and Stop when running, Restart when crashed, Start when stopped, and ···), and a tab list on the left. It opens from the project name in the list (on the Logs tab when the project is crashed or starting, otherwise on General), from Project settings… in the ··· menu (General), and from View log or View logs (Logs, with that process selected). In the list, hovering a row tints it, and hovering the name underlines it in blue with a small › after it and a hand cursor; double-clicking an empty part of the row also opens the page.

The first tab is **Logs**. Its first line is the source picker: **All**, then one button per process of this project with a status dot and short state (for example `npm install` "done · before start", `next dev` "exit 1"; for a PHP project `nginx :8081`, `php-cgi 8.4 :9101`, then each long-running command). The buttons wrap to at most two lines; if more are needed, the rest go into a "+N ▾" button with a dropdown list. A source that failed (exit code not 0) is always placed on the first line and never hidden in "+N". The second line shows the log file path, size and state (for All: "All processes · merged by time" and the folder), with Follow, Clear, Open file (single source only) and Show in folder at the right. Then the Hint box when PenDevo recognises the error, then the log on a dark panel that fills the rest of the page and scrolls inside itself. **All** merges every process's log by time; each line starts with a fixed-width, coloured prefix and a bar (`queue  │`, `nginx  │`, `php    │`, `vite   │`), one colour per process, like `docker compose logs`. PenDevo keeps the last 5,000 lines of each source in memory for this view and reads older lines from the files only when the user scrolls up. The page opens on All when no source has failed, otherwise on the failed source. The Logs tab has no Save footer. The settings tabs follow, sharing one Save and restart button:

- **General:** name, folder, web root (for example `public/` for Laravel), domain, aliases.
- **Runtime:** PHP version, Apache or Nginx and its version, Node.js or Bun version (for projects with Node processes), backend port, `php-cgi` port, number of PHP workers.
- **PHP:** `memory_limit`, `upload_max_filesize`, `post_max_size`, `max_execution_time`, `max_input_vars`, `display_errors`, `date.timezone`. Each row shows the project value, the app default from Settings, and a "changed" chip with Reset when it differs. An empty or default value follows Settings. `post_max_size` is automatic and never smaller than `upload_max_filesize`. Everything else (extensions included) goes in the project's `php.override.ini`, which PenDevo loads last, never rewrites, and opens with the "Open php.override.ini" button.
- **Node:** start timeout (how long to wait for the port to answer before the start fails; default 120 s, since a first Next.js compile can be slow) and `NODE_OPTIONS`.
- **Environment:** key = value pairs passed to every process of the project.
- **Proxy:** `proxy_read_timeout` for this project (default 300 s).
- **Behaviour:** Run app processes in **PenDevo (logs)** (default) or **Terminal window** (see Run in a terminal window); Window (the shell from Settings → Terminal, and "Keep the window open after the app exits", on by default); After a crash: restart automatically (not available in Terminal window mode); When PenDevo opens: start this project.

PenDevo keeps related limits in step so they never disagree: the web server's upload limit (Apache `LimitRequestBody`, Nginx `client_max_body_size`, whose default is only 1 MB) follows `upload_max_filesize`, and the FastCGI timeout (Nginx `fastcgi_read_timeout`, Apache's FastCGI proxy timeout, both 60 s by default) follows `max_execution_time`. The screen shows these derived values in a "Kept in step for you" note. Saving regenerates the project's config files and restarts only that project's `php-cgi` and web server; the footer says so before the user saves.

**Xdebug per project.** The PHP tab starts with an Xdebug switch (off by default). Turning it on downloads the Xdebug DLL that matches the project's PHP build (version, NTS, x64, compiler) from xdebug.org once per PHP version into `<data>\bin\php\<version>\ext\`, adds `zend_extension`, `xdebug.mode=debug`, `xdebug.start_with_request=yes`, `xdebug.client_host=127.0.0.1` and `xdebug.client_port=9003` to that project's generated `php.ini`, and restarts its php-cgi; the project row shows an "Xdebug" chip while it is on. Other projects on the same PHP version are not affected. **Copy VS Code launch.json** copies a ready `launch.json` configuration ("Listen for Xdebug", port 9003); **PhpStorm help** opens a short guide. Because the code runs from its own folder, no path mapping is needed. Xdebug slows PHP, so the switch never turns on by itself.

**Runtime versions and switching**

- A project saves exact versions: `php = "8.3.14"`, `web_server = { kind = "nginx", version = "1.30.8" }`, `node = "24.11.0"` (or Bun). Start runs exactly those builds from `bin\<kind>\<version>\`. Projects on different versions of the same server run side by side.
- New projects take the defaults from Settings (PHP, web server, Apache version, Nginx version, Node.js, Bun); when no default is set, the newest installed stable version. The Version dropdowns list installed versions first, then downloadable ones; picking a downloadable one installs it before the project is created.
- Installing a newer version never changes existing projects. Project settings shows a hint such as "Nginx 1.31.10 is installed. Switch?".
- Removing a version in Components is blocked while a project uses it, and the message names those projects. If a project's version is missing at start (folder deleted by hand), the start fails with two fixes, Install \<version> or Switch to \<nearest installed>; PenDevo never silently uses another version.
- Any of these can change on an existing project, running or not, in Project settings → Runtime. Save and restart restarts only what changed:
  - **PHP version:** restarts php-cgi with a php.ini regenerated for that version. If `composer.json` requires a PHP version the new one does not satisfy, show a warning before saving.
  - **Apache ↔ Nginx or another version:** stops the old web server and starts the new one on the same backend port, so the proxy route and domain do not change. Switching to Nginx shows a warning when the project has a `.htaccess`: Nginx does not read it. PenDevo generates the standard rules for the template (Joomla, WordPress, Laravel: `try_files $uri $uri/ /index.php?$args`) and includes the project's `nginx.override.conf` (never rewritten) for custom rules; Apache projects get `apache.override.conf` the same way.
  - **Node.js or Bun version:** restarts the project's processes. When the major version changes (or Node ↔ Bun), `node_modules` is reinstalled before the next start, because native modules are built for one runtime version.
- Config templates are kept per server line (Apache 2.4, Nginx stable and mainline); snapshot tests run for every version in the catalog.
- The Web proxy runs its own Nginx version (Settings → Web and domains → Proxy Nginx, default newest installed stable); changing it restarts only the proxy.

* **Dependency install before start, only when needed.** `composer install` when `vendor/` is missing or `composer.lock` is newer than `vendor/composer/installed.json` (after a successful install PenDevo sets that file's modified time to now, because Composer leaves it untouched when there is nothing to install); `npm install` when `node_modules/` is missing or `package-lock.json` is newer than `node_modules/.package-lock.json`; `bun install` the same way with `bun.lock`. The package manager is picked from the lockfile (npm, Bun, pnpm or yarn through corepack). A failed install stops the start and shows its log.
* **Long-running processes.** Each has a name, a command and an auto-restart switch, and runs as its own service: own status, own log, own Restart button, inside the project's Job Object. `{port}` is replaced with the project's port.
* **Start order:** dependency installs → php-cgi and web server (PHP projects) → processes. Stop runs in reverse order.
* **Template defaults:**

| Template | Install before start | Processes |
| --- | --- | --- |
| Blank with PHP, Existing folder with PHP files | `composer install` if `composer.json` exists; `npm install` if a Node.js is chosen and `package.json` exists | none |
| Joomla, WordPress | `composer install` if `composer.json` exists; `npm install` if a Node.js is chosen and `package.json` exists | none (add `npm run watch` for template or extension assets) |
| Laravel | `composer install`, `npm install` | none: `npm install` and `npm run build` run once when the project is created; run `npm run dev` in a terminal for Vite's hot reload |
| Next.js | `npm install` | `npm run dev -- -p {port} -H 127.0.0.1` |
| Nuxt | `npm install` | `npx nuxi dev --port {port}` |
| Vite | `npm install` | `npm run dev -- --port {port} --strictPort` |
| Existing folder with `package.json` | `npm install` or `bun install` | `npm run dev` or `bun run dev` |

- Commands come only from the project settings the user saved; PenDevo never runs a `package.json` script the user did not choose.
- Commands must not wait for input. Anything interactive goes through Open terminal.

**Node and Bun projects**

- Runtime per project: Node.js (version chosen) or Bun; its folder is first on `PATH` for every command of that project.
- Commands run through `cmd.exe /D /S /C`, so `npm`, `npx` and `pnpm` shims work; environment includes `PORT`, `HOST=127.0.0.1`, `BROWSER=none`, `FORCE_COLOR=1`.
- The project port is enforced with each tool's port flag (and `--strictPort` for Vite), so a dev server never moves to another port silently; a busy port is an error.
- The URL printed by the dev server (`Local: http://...`) is detected from the log and used by the Open button; status still turns Running only when the port answers.
- Reinstall dependencies (··· menu): stops the project's processes, runs the install with live output, then starts them again (avoids Windows `EBUSY`/`EPERM` file locks in `node_modules`).
- Open terminal here (··· menu): a new terminal window in the project folder with the project's environment (see Terminals and the activate command below), outside the project's Job Object, for `npm install <package>`, `bun add`, `npx` tools and interactive prompts.
- **Start sequence of a Node or Bun project:** check the backend port by binding → build the environment (the project's Node or Bun folder first on `PATH`, `NPM_CONFIG_PREFIX` for that version, `PORT`, `HOST=127.0.0.1`, `BROWSER=none`, `FORCE_COLOR=1`, `NODE_OPTIONS`, the Environment tab; the app's own `.env` is left to the framework) → install step when needed ("Step 1 of 2", log in `install.log`, a failure stops the start and opens the log) → dev command ("Step 2 of 2", state Starting until the port answers or the start timeout ends) → Running, with the `Local: http://...` URL read from the log. A crash goes to Crashed with no automatic restart.
- **Changing the Node or Bun version** (Project settings → Runtime) saves the exact version. A patch or minor change only restarts the processes. A major change, or Node ↔ Bun, marks the project "dependencies need reinstall": the next Start removes `node_modules` and runs the lockfile's clean install (`npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable`, `bun install --frozen-lockfile`). Before saving, compare the new version with `.nvmrc`, `.node-version` and `engines.node` and warn when it does not match; when a folder is added, use those files to suggest the version.
- **Global npm packages are per Node version:** `NPM_CONFIG_PREFIX` points to `<data>\bin\node\<version>\global\`, so `npm i -g` for one version never breaks another.
- **Terminals and the activate command.** Open terminal here starts the shell process directly with the project's full environment block and the project folder as working directory; never through `wt.exe`, which can open a tab in an existing Windows Terminal window that does not get the environment (when Windows Terminal is the default terminal app, the window still appears there with the right environment). Shell choice follows Settings → General → Terminal: **Auto** (default) uses the first that exists of PowerShell 7 (`pwsh.exe`, found on `PATH` and in `%ProgramFiles%\PowerShell\7\`), Windows PowerShell 5.1 (`powershell.exe`), then `cmd.exe`; the user can also pick one of the three explicitly, and if that one is missing PenDevo falls back to Auto and says so. PowerShell starts with `-NoLogo -NoExit` and a short prompt line showing the project's runtime versions. PenDevo also writes `<data>\projects\<name>\activate.ps1` and `activate.cmd` (never into the code folder), rewritten whenever the project's runtime changes; Copy activate command copies the line for the user's chosen shell (for example `. 'D:\PenDevo\data\projects\shop-next\activate.ps1'`) so VS Code or any open terminal gets the same environment. After a runtime change, a toast reminds the user that terminals already open keep the old versions.
- **Blank projects.** The Blank template asks for a runtime: PHP, Node.js or Bun. Every Blank project creates the folder (it must be empty or not exist yet; a folder with files shows "This folder is not empty, use Existing folder") and writes nothing into it. Blank with PHP serves the folder with the chosen web server; Blank with Node.js or Bun saves the project with no start command. If "Open a terminal in the folder after creating" is ticked, PenDevo opens Open terminal here right away, so the user can run any setup tool (`composer create-project laravel/laravel:^10.0 .`, `npm create astro@latest .`, `npm create hono@latest .`, `bun init`) with the project's runtime on PATH.
- **Not set up yet.** A Node or Bun project with no start command is in this state: dashed row border, dashed grey dot, status "Not set up", no Start button, Open terminal and ··· on the row. The row opens by itself and shows a hint with an example setup command and a **Set start command** button (opens On start commands), or the suggestion bar once `package.json` is found. It counts as Stopped in the status filter. It leaves this state when the user saves a start command, by Use this on a suggestion or by the dialog.
- **Suggested start command.** While a project is Not set up yet (and when any project's `package.json` changes), PenDevo watches the project folder for `package.json` (folder watch through the `notify` crate, plus a re-check when the window gets focus). When it appears, read `dependencies`, `devDependencies` and `scripts`, pick the `dev` script (else `start`), pick the package manager from the lockfile (npm by default), and add the port flag the framework needs so the dev server listens on the project's app port. Use this saves the command; Edit opens the On start commands dialog with it filled in. Nothing is saved without one of those clicks.

  | Detected (by dependency) | Suggested command with npm |
  | --- | --- |
  | `astro` | `npm run dev -- --port {port} --host 127.0.0.1` |
  | `vite`, `@sveltejs/kit`, `@remix-run/dev` (Vite) | `npm run dev -- --port {port} --strictPort --host 127.0.0.1` |
  | `next` | `npm run dev -- -p {port} -H 127.0.0.1` |
  | `nuxt` | `npm run dev -- --port {port} --host 127.0.0.1` |
  | `@angular/cli` | `npm run start -- --port {port} --host 127.0.0.1` |
  | anything else (`express`, `hono`, `fastify`, plain scripts) | `npm run dev`, relying on the `PORT` environment variable |

  For pnpm, yarn and Bun the `--` is left out (`pnpm dev --port {port}`, `bun run dev --port {port}`). `{port}` is stored literally and filled in at each start, so Reassign ports keeps working. When the framework is unknown the suggestion bar adds "Make sure the app listens on the PORT variable".
- **Running in a terminal.** A user may start the dev server from a terminal instead of the Start button. Every 2 seconds while the window is visible (and once on focus), for each project that PenDevo is not running, read the listening sockets with `GetExtendedTcpTable` (`TCP_TABLE_OWNER_PID_LISTENER`, IPv4 and IPv6). A listener belongs to the project when its port is the project's app port and either its image path (`QueryFullProcessImageNameW`) is inside the project's runtime folder or project folder, or its parent chain (`CreateToolhelp32Snapshot`) reaches a terminal PenDevo opened for that project (PenDevo keeps the PIDs of the terminals it opens). A listener on the port that does not belong is the usual "port used by another program" error. A belonging process gives the state **Running in terminal**: dashed green dot, the line "Started from a terminal · PID · port · logs are in that terminal", Open works through the web proxy, no log view, and it counts as Running in the filter. PenDevo only reads; it never attaches to, injects into or reads the memory of that process.
- **Stop… for a terminal process** asks first: "Stop node.exe (PID 18240)? It was started from a terminal. The terminal stays open." On confirm, terminate the listener and its child processes found in the snapshot (`OpenProcess` with `PROCESS_TERMINATE`, then `TerminateProcess`), never the shell above it.
- **Start while running in a terminal** opens a dialog: "bun-api is already running in a terminal (PID 18240)." Buttons **Stop it and start here** (stop as above, then the normal start sequence) and **Keep it** (closes the dialog).
- **Wrong port warning.** If a process started from a terminal PenDevo opened for the project listens on a port other than the project's app port (Vite ignores `PORT` and uses 5173, for example), the row is tinted amber, opens by itself and shows "Listening on :5173, not on its port :3005, so \<domain> can't reach it" with **Fix start command**, which opens the suggestion for that framework. The web proxy is not changed to follow the wrong port.
- **Run in a terminal window** (Project page → Behaviour, per project, Node and Bun projects and the long-running commands of PHP projects; web servers and php-cgi always run in the background). Each app process starts in its own console window instead of writing to a log file, so it behaves exactly like a command typed by hand: colours, progress bars, Vite's `r`/`o`/`h` keys, prompts and Ctrl+C. PenDevo still owns the process:
  - It creates the shell itself with `CreateProcessW` and `CREATE_NEW_CONSOLE`, inside the project's Job Object (same JOB\_LIST rule), with the project's environment block and folder, never through `wt.exe` (when Windows Terminal is the default terminal app the window still opens there). The shell follows Settings → Terminal. PowerShell runs `-NoExit -Command "<command>; Set-Content '<data>\run\<project>-<process>.exit' $LASTEXITCODE"`; cmd runs `/K` with `& echo %errorlevel% > ...`. Without "Keep the window open" it runs `-Command`/`/C` and the window closes with the app.
  - The window title is "PenDevo · \<project> · \<process>" (set with `$Host.UI.RawUI.WindowTitle` or `title`).
  - Status: Starting until the port answers, Running while it does; Crashed when the exit file appears with a code other than 0 (the window stays open on the error); Stopped when the user closes the window (the Job Object's active process count drops to zero). Stop and Restart terminate the job, which closes the window.
  - Install steps (`npm ci` and the like) still run in PenDevo with logs before the window opens.
  - The Logs tab shows the process as "terminal window" with a dashed green dot and, instead of a log, a panel: "Running in its own terminal window", window title, shell, PID and port, **Bring window to front** (`AllowSetForegroundWindow` then `SetForegroundWindow` on the console's window, found from the shell PID) and **Show logs here instead** (opens Behaviour). Hint boxes and All do not cover this process.
  - Restart automatically on crash is off and disabled in this mode. "Start when PenDevo opens" opens the windows too.
  - After the MVP: an embedded terminal in the Logs tab (ConPTY with `alacritty_terminal`), which keeps both the interactivity and the log file.
- A failed install that mentions `node-gyp` shows a hint that native modules need Python and Visual Studio Build Tools.

**Databases and services (independent)**

In the MVP every component runs on its own. Database instances, Redis and Mailpit are started and stopped from their own screens; projects do not depend on them and are never linked to them. A project connects to a database with details the user copies from the Databases screen into the project's own config.

- Screens: Projects, Databases, Services, Components, Terminal PATH, Settings (project logs live on each project page, service logs in a dialog). The New project form has no database or service options.
- **Instances:** each is named, has its own port and data folder (`data/<instance>`), and a "Start when PenDevo opens" switch. Several instances of the same engine may run side by side (MySQL 8.4 on :3307, MySQL 8.0 on :3308). Redis instances work the same way. MariaDB, PostgreSQL and MongoDB were added after the MVP behind the same engine interface (`docs/design-updates.md`, J, N and AI). A MongoDB instance listens on 127.0.0.1 only with authentication off by default (a switch in its Config turns it on, with PenDevo's own `pendevo_admin`). Meilisearch (design updates AO) is a search instance next to Redis: it has indexes instead of databases, listens on 127.0.0.1 only with its master key off by default (a switch in its Config turns it on with a key PenDevo makes and keeps), and backs up as dumps of the whole instance that Restore puts back in place of all its data.
- **Mailpit** is one service with its own Start and Stop. Every PHP project's `php.ini` points `mail()` at it; mail is only caught while it runs.
- **Databases list** per instance: name, size, last backup; actions Copy URL, Copy .env (the `DB_HOST=127.0.0.1`, `DB_PORT`, `DB_USER`, `DB_PASSWORD`, `DB_NAME`, `DATABASE_URL` lines), Backup, Drop. Drop needs the name typed and always makes a backup first (`backups/<instance>/<db>-<date>.sql.gz`).
- **Create database:** instance, name, charset and collation, and an optional new user that gets all privileges on that database.
- **Users list** per instance: user and the databases it can use; actions Edit access, Reset password, Delete. Passwords are stored encrypted with Windows DPAPI.
- **Create user / Edit access:** instance, user name, generated or typed password, and a checklist of databases (or all databases, including new ones). The MVP grants all privileges on the ticked databases to `user@127.0.0.1` and `user@localhost`; unticking runs `REVOKE`.
- **Reset password:** generated or typed. PenDevo warns that projects connecting as that user need the new password in their config; it does not edit project files.
- **Root password:** set or change it; if forgotten, PenDevo restarts the instance once with a one-time `--init-file` that resets root to empty, then deletes the file.
- **`pendevo_admin`:** an internal user with a random password, created when an instance is initialized. PenDevo uses only this account for its own work (create, drop, backup, shutdown), so changing root never locks the app out.
- Joomla and WordPress templates do not create a database: the user creates one in Databases and enters its details in the installer.
- **Import and restore (Import… in the Databases card, dialog 2.7).** Choose the instance and the target database, then the source: a file (`.sql`, `.sql.gz`, or `.zip` holding one `.sql`; dumps from phpMyAdmin, Adminer, mysqldump and hosting panels) or one of PenDevo's own backups of that database (this is how a backup is restored). Options, both on by default: back up the database first, and drop all its tables before importing. The import streams the file through the instance's `mysql` client as `pendevo_admin` with a progress bar (bytes read of total), never loads the whole file into memory, and maps collations the server does not know (for example `utf8mb4_0900_ai_ci` on MariaDB, or MariaDB's `utf8mb4_uca1400_ai_ci` on MySQL) to the server's nearest utf8mb4 collation, listing what it changed. A failure stops, keeps the log, and offers to restore the backup it just made. Cancel stops the client and leaves the database as the backup can restore it.
- **Database tools.** The connection box under the Users table has **Adminer** and **HeidiSQL** buttons (MySQL, MariaDB and PostgreSQL). MongoDB has **Open in Compass** instead when MongoDB Compass is installed (the user's own install; PenDevo never downloads it), and a **Get Compass** link to MongoDB's download page when it is not (design updates AI). Adminer is a single PHP file shipped as a component; the first click starts it on the newest installed PHP with PHP's built-in server on a free internal port, adds the proxy route `adminer.localhost`, and opens it already pointed at the selected instance (the user still types the password); it stops when PenDevo closes. Adminer opens only from PenDevo's button and signs in only to PenDevo's own instances (design updates BF). HeidiSQL is used only if installed (found in `%ProgramFiles%\HeidiSQL\` or on `PATH`); PenDevo starts it with host, port and user on the command line (no password), and the button says "Install HeidiSQL" with a link otherwise.
- **Backups** are `.sql.gz` files in `<data>\backups\<instance>\<db>-<yyyy-mm-dd-hhmm>.sql.gz`, made with the instance's `mysqldump --single-transaction --routines --triggers`; Databases shows the date of the last one, and the Import dialog lists them newest first. PostgreSQL backups are `pg_dump` files gzipped the same way; MongoDB backups are `<db>-<yyyy-mm-dd-hhmm>.archive.gz` made with `mongodump --archive --gzip`, and its Import takes `.archive.gz`, `.archive` and a zipped `mongodump` folder. MongoDB Database Tools are downloaded by the first Backup or Import (design updates AI).

**Settings screen**

- **Four tabs** in a row under the Settings title: **General** (data and projects folders, restart projects that were running when the app closed, when the window is closed, terminal, editor, max log size, the log and diagnostics links), **New projects** (default builds and PHP defaults), **Web and domains** (Web proxy port and Nginx, domain suffix and its DNS rule, local HTTPS, Sharing) and **Ports and network** (port ranges, HTTP proxy for downloads). Inside a tab each group has a small heading and most fields sit one per row, so build folder names show in full. A tab with unsaved edits shows a small blue dot after its name, red when a field in it is typed wrong. One **Save** and one **Reset** in the header work across all tabs; a wrong field keeps Save disabled and the message names its tab. Details in design updates V.
- **Folders live next to the exe by default.** `<root>` (`PENDEVO_HOME`) is the folder that contains `pendevo.exe`. On every start PenDevo creates what is missing: `<root>\data\` (components in `bin\`, generated config in `etc\`, `logs\`, database files in `data\`, `backups\`, `proxy\`, per-project `projects\<name>\` with the activate scripts, `settings.json`) and `<root>\www\` for new projects. Example: `D:\PenDevo\pendevo.exe`, `D:\PenDevo\data\`, `D:\PenDevo\www\`. Copying the whole `D:\PenDevo\` folder to another machine keeps everything (portable).
  - Before creating them, PenDevo checks that `<root>` is writable by test-writing a file. If the exe sits in a protected place (`Program Files`, `Windows`) or a read-only drive, it uses `%LOCALAPPDATA%\PenDevo\` instead and says so once.
  - It warns, without blocking, when `<root>` is inside a OneDrive, Dropbox or Google Drive synced folder (Desktop, Documents and Downloads often are), because sync locks `node_modules` and database files; when `<root>` contains spaces or non-ASCII characters, which break some native module builds; and when `<root>` is longer than about 40 characters, because deep `node_modules` paths can pass Windows' 260-character limit. The suggested fix is a short path such as `D:\PenDevo\`.
  - Both folders can be changed in Settings. Changing the data folder stops everything, copies the data to the new place, checks it, then restarts; the old folder is kept until the user deletes it. Changing the projects folder only affects new projects; existing projects keep their paths.
  - `PENDEVO_HOME` set in the environment overrides the exe's folder, for development and tests.
- **Copy diagnostics** copies plain text for a bug report: PenDevo version and build, Windows version and display scaling, data and projects folders (with the OneDrive/space/length warnings), installed components and versions, every service with state, ports and PID, the proxy routes, and the last 50 error lines of the PenDevo log. Passwords, environment values and database names are left out.
- **Check for updates** runs only when clicked: one HTTPS request to the GitHub Releases API of the PenDevo repository. If a newer release exists it shows the version and opens the release page in the browser; nothing is downloaded or installed (auto-update stays out of the MVP).

**Running and monitoring**

- Start and stop a whole project; restart one service.
- Live status per service: Stopped, Starting, Running, Stopping, Crashed, with the reason and the last log lines on a crash.
- php-cgi and the project's web server (Apache or Nginx) restart automatically after a crash (at most 3 times per minute).
- Logs: live log per process, ANSI colours kept, follow new lines, Clear view. There is no separate Logs screen. Project processes are shown in the project page's Logs tab. Shared services open the **Service log** dialog from a Log button: Web proxy and Mailpit in Services, each database instance in Databases. PenDevo's own log opens from Settings → General. A source with several files shows a tab per file (Apache: console, apache-error.log, apache-access.log; Nginx and the Web proxy: access.log, error.log; PHP: console, php-error.log; MySQL: mysql-error.log; Node/Bun: app.log, install.log), all under `logs\<project>` or `logs\<instance>`. In the project Logs tab, the All source merges every process by time with coloured prefixes (see Project menu and Project settings). Open file opens the raw log with the editor set in Settings ("Editor for code and logs") or, when that is empty, the Windows default program; Show in folder runs `explorer /select`. Log files are opened with `FILE_SHARE_READ`, `FILE_SHARE_WRITE` and `FILE_SHARE_DELETE` so editors can read them while they grow and truncation never fails.
- **Log pipeline (performance).** A chatty process must never slow the app or the process itself, and the app must stay smooth with six sources in All.
  1. **Write:** every service writes its stdout and stderr straight to its log file (see Process creation: Logs go straight to files). No pipe passes through PenDevo, so a Node app's synchronous `console.log` never waits on PenDevo, even when the UI is busy.
  2. **Rotate while running:** a log watcher checks file sizes every 5 s. Past the limit from Settings ("Max size of one log file", default 20 MB) it does a copy-truncate: copy `app.log` to `app.1.log` (shifting `app.1.log` to `app.2.log`, keeping two old files), then truncate `app.log` to zero. Children write in append mode, so they continue at the new end; at most a few lines written during the copy can be lost. Nginx-written files use `nginx -s reopen` after a rename instead; Apache logs go through the bundled `rotatelogs.exe`. On every start a file over the limit is also rotated.
  3. **Tail:** one background thread per open source reads new bytes from the file (polling every 100 ms, or `ReadDirectoryChangesW`), never under a UI lock.
  4. **Clean up for display only** (the file stays raw): split on `\n`; a `\r` without `\n` overwrites the current line instead of adding one (progress bars, spinners); keep ANSI colour codes (SGR) and drop every other escape sequence (cursor moves, erase line); an erase-screen sequence adds a dim "── screen cleared ──" line instead of clearing; a line longer than 4,000 characters shows its start and "… (+N chars)".
  5. **Buffer:** each source keeps a ring buffer of the last 5,000 cleaned lines in the core, each line with its time and source, so All can merge by time.
  6. **Draw:** only the visible rows (see UI rules: the log view). When the UI falls behind, it jumps to the newest lines; nothing is lost from the file.
  7. **Rate hint:** a source writing more than about 2,000 lines a second shows a small "high log rate" chip in the Logs tab. Nothing is throttled or dropped from the file.
  8. **Raw files:** Open file ▾ lists the current file and the rotated ones (`app.1.log`, `app.2.log`) and opens the chosen one in the editor from Settings; the raw file may contain `\r` progress output that the view had collapsed.
- **What the log pipeline changes, and what it does not.**
  - **Viewing only:** tail, clean-up, the 5,000-line buffers, drawing only visible rows and the "high log rate" chip only make PenDevo itself light and smooth. They never change a process, a dev server or the content of a log file; with PenDevo closed, processes write their logs exactly the same.
  - **Files on disk:** rotation while running changes the files: `app.log` is copied to `app.1.log` and emptied (a few lines written during the copy can be lost). For Apache it changes the generated config (logs piped through `rotatelogs.exe`, one small `rotatelogs` process per log file, inside the project's job); for Nginx PenDevo sends `nginx -s reopen` after renaming. The goal is that a project running for days never fills the disk.
  - **How a process runs:** only Terminal window mode, which is opt-in per project; the default stays in PenDevo with log files.
  - **Not a speed-up for apps:** none of this makes a project or dev server run faster. Because logs go straight to files (an existing rule), writing logs never waits on PenDevo.
- PHP `mail()` delivered to the Mailpit service while it runs.

**Safety**

- App crash or forced close stops every service (Job Objects).
- Next launch finds services left from a previous session and offers Re-attach or Stop.
- Closing the window stops MySQL gracefully before exit; only one PenDevo instance runs at a time.

**Web proxy and domains**

One shared Nginx process, the **Web proxy**, listens on `127.0.0.1:80` and sends each project domain to that project's own backend port. Every project still runs its own web server (or dev server) and its own `php-cgi`, exactly as before; the proxy only adds a second way in, so a project stays reachable on its own port when the proxy is stopped.

- Each project has a domain `<name>.localhost` (editable, must be unique, lowercase `a-z 0-9 -`) and optional aliases that also end in `.localhost`. Browsers resolve `*.localhost` to the loopback address on their own, so no hosts file and no admin rights are needed. Another suffix such as `.test` can be set in Settings (see "Custom domain suffix" below).
- **Server-side calls to `*.localhost`.** Browsers resolve `*.localhost` themselves, but server-side code (Next.js server components calling `shop-api.localhost`, Node fetch, PHP, Composer) asks Windows, whose resolver may not resolve subdomains of localhost. PenDevo does **not** edit the hosts file in the MVP. Instead each project's own processes resolve `*.localhost` to `127.0.0.1` themselves, inside the process, before Windows is asked (RFC 6761 treats every `*.localhost` name as the local machine). Nothing system-wide changes and no admin rights are needed. Per runtime:
  - **Node.js:** PenDevo ships one CommonJS file, `<data>\lib\pendevo-dns.cjs`, and loads it before the app's code with `--require "<data>\lib\pendevo-dns.cjs"` in `NODE_OPTIONS`. Always `--require`, never `--import`: it exists in every Node version, so a terminal that switches to an older Node (nvm, a global install) never fails with `bad option: --import`, and it still runs before ESM apps because they share the same `dns` module. The module wraps `dns.lookup` and `dns.promises.lookup`: a name equal to `localhost` or ending in `.localhost` (case-insensitive, trailing dot ignored) returns `127.0.0.1`, family 4 (an array when `all: true`), asynchronously like the original; every other name goes to the original function unchanged. `fetch` (undici), `http`/`https`, axios, Prisma and other clients that connect through `net` use `dns.lookup`, so they are covered. Not covered: `dns.resolve*`, native addons with their own resolver.
  - The flag is added in front of the user's own `NODE_OPTIONS` (Node tab), never replacing it; it is set for every Node process of the project, for Open terminal here, for Terminal window mode, and in `activate.ps1` / `activate.cmd`, so anything typed in those terminals and child processes started by npm scripts inherit it. A terminal not opened by PenDevo gets it only after the user runs Copy activate command there. Node tab → "Resolve \*.localhost to 127.0.0.1 inside this project", on by default. A script that sets `NODE_OPTIONS` itself (for example `cross-env NODE_OPTIONS=--max-old-space-size=4096 next build`) replaces the variable for that process, so the preload is lost there; see the Hint below.
  - **Bun:** use Bun's preload if it can be set without touching the project (an environment variable or a command-line flag added by PenDevo); never write `bunfig.toml` into the code folder. Verify during the Node milestone; if it cannot be done that way, Bun falls back to the hint below.
  - **PHP:** curl-based clients (Guzzle, the Laravel HTTP client, Composer) are expected to resolve `*.localhost` to loopback inside libcurl without asking Windows; verify with the bundled PHP builds. `file_get_contents('http://…')` and other stream wrappers use the Windows resolver and may still fail.
  - **Everything else:** the ··· menu has **Copy internal URL** (`http://127.0.0.1:<backend port>`), and the Logs tab shows a Hint when a line contains `ENOTFOUND <name>.localhost`, `getaddrinfo` failing for a `.localhost` name, or `Could not resolve host: <name>.localhost`: "This process can't resolve \<name>.localhost. Use http://127.0.0.1:\<port> for calls between projects (··· → Copy internal URL)." When the failing process is Node and the resolve switch is on, the Hint adds: "A script may be replacing NODE\_OPTIONS (for example cross-env). Add `--require "<data>\lib\pendevo-dns.cjs"` to it, or use Copy internal URL." with a button that copies that flag.
- **Custom domain suffix (milestone 10).** Settings › Web and domains can change the suffix from `.localhost` to one typed by the user, `.test` suggested (`a-z 0-9 -`, one label). Refused: suffixes on the browsers' HSTS preload list (`.dev`, `.app`, `.page` and the like, which only open over HTTPS), common real top-level domains (`.com`, `.vn`, …) and special ones (`.local` for mDNS, `.onion`, `.invalid`, `.arpa`).
  - Save with a new suffix first shows "Change the domain suffix", which lists every project domain and alias that moves (`shop.localhost` → `shop.test`); after the confirmation they are renamed and the proxy reloads. No project restarts. Every route also answers the `.localhost` twin of each name, so old links keep working. Adminer follows the suffix (`adminer.test`).
  - While the suffix is not `.localhost`, the core runs a small DNS server on `127.0.0.1:53` (UDP and TCP, inside the PenDevo process): an A query for `<name>.<suffix>` gets `127.0.0.1` (TTL 60 s), other record types for those names get an empty answer, and every other name is refused. If port 53 is taken, Settings shows the error.
  - Windows sends only the suffix's queries there through one NRPT rule in `HKLM\SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig\{6A5E1F3C-2B7D-4C19-9E84-50454E44564F}` (the values `Add-DnsClientNrptRule` writes, server `127.0.0.1`). PenDevo reads the rule without admin rights (on start, after a change and when the window gets focus) and shows it as set up, missing or set up for another suffix.
  - **Set up** writes `<data>\etc\dns\pendevo-dns-rule.reg` and, only when the rule is missing or out of date, starts one elevated command through the UAC prompt: `cmd.exe /d /s /c "reg.exe import "<file>" && sc.exe control Dnscache paramchange"` (`paramchange` makes the DNS Client read the rule at once). **Remove** runs `reg.exe delete "HKLM\…\{6A5E1F3C-…}" /f && sc.exe control Dnscache paramchange` the same way. A rule that is already right never asks again; the rule stays across restarts. Settings shows the exact command with Copy so it can be run by hand in Command Prompt opened as administrator.
  - Server-side code: the Node preload answers the custom suffix too (`PENDEVO_DNS_SUFFIXES`, for example `localhost,test`), and the Logs Hint recognises `<name>.<suffix>` and adds that Windows resolves it only through the DNS rule (Settings › Web and domains).
- Request path: browser → proxy :80 → project web server (Apache or Nginx, range from 8080) → `php-cgi` (range from 9100). Node and Bun projects: proxy → dev server (range from 3000). Ports are chosen once when the project is created and saved in the project config; each Start only re-checks them by binding.
- Generated files under `<data>\proxy\`: `nginx.conf` (one worker, `map $http_upgrade $connection_upgrade`, a default server, `include sites/*.conf`), `sites\<project>.conf` (one `server` block per project), `html\` (built-in pages), `logs\`. The proxy's Nginx is a separate process from any project's Nginx, with its own prefix folder, pid file and logs.
- Each `server` block: `proxy_pass http://127.0.0.1:<backend port>`; `proxy_set_header Host $host` so WordPress and Joomla build URLs from the domain; `X-Forwarded-For` and `X-Forwarded-Proto`; `proxy_http_version 1.1` with `Upgrade` and `Connection` headers so Vite, Next.js and Nuxt hot reload works through the domain; `client_max_body_size 0` so large uploads (Joomla extensions, WordPress plugins) never get 413; `proxy_read_timeout 300s`; `error_page 502` to a built-in page that says the project is stopped and to press Start in PenDevo.
- The default server (an unknown domain, or plain `http://localhost`) shows a built-in page listing every project with its domain and status.
- When a project is created, renamed, deleted or its domain, aliases or backend port change, PenDevo rewrites that project's file, runs `nginx -t`, and only on success runs `nginx -s reload`. A failed test keeps the old config running and shows the error. The proxy is never stopped to apply a change.
- **One reload queue.** Every proxy change (a project starting, stopping, renamed, a domain or port change) goes through a single queue in the core. The queue waits 200 ms to gather changes, writes all changed files, runs `nginx -t` once and, on success, `nginx -s reload` once. Two projects starting at the same moment therefore never overwrite each other's config or race two reloads.
- **Old workers do not linger.** The proxy config sets `worker_shutdown_timeout 10m;`. After a reload, old workers finish open requests and keep open WebSockets (HMR) for at most 10 minutes; browsers' HMR clients reconnect by themselves.
- The proxy follows the service state machine. It restarts automatically on crash (3 times per 60 s, like `php-cgi`), and starts when PenDevo opens unless the user turns that off.
- Before starting, PenDevo checks port 80 by binding. If it is taken, it shows the owner: a PID and process name, or for PID 4 ("System") the hint that http.sys (IIS, World Wide Web Publishing) holds it, with `netsh http show servicestate`. The user can then pick another proxy port in Settings; domains then include that port.
- Settings: proxy port (default 80) and the domain suffix (`.localhost` by default; see "Custom domain suffix"). Services screen: the Web proxy card described in 3.1. Start, stop and restart of projects stay on the Projects screen.
- Projects open by domain everywhere in the UI. WordPress stores its site URL at install time, so the site must be installed and used through the domain, not the backend port.
- Server-side code that calls its own site (PHP `file_get_contents`, `fetch` in a Next.js server component) should use `http://127.0.0.1:<backend port>`; resolution of `*.localhost` by non-browser clients on Windows must be tested before relying on it.

**Out of scope for the MVP** (do not build): local HTTPS, Cloudflare Tunnel, MariaDB, PostgreSQL, MongoDB, tray icon, editing `php.ini` or extensions in the UI, cron jobs, auto-update of the app, multiple UI languages (no translation layer yet), a built-in interactive terminal (ConPTY), linking databases and services to projects (starting them with the project, passing credentials, used-by tracking), custom before-start commands such as database migrations, hosts-file editing, a single shared Apache or Nginx serving several projects, stopping idle projects automatically, macOS and Linux.

**After the MVP (ideas taken from DDEV, in rough order):** more templates (Drupal, TYPO3, Craft CMS, Symfony, Magento) through `composer create-project`; Share, a public URL for a project through a `cloudflared` quick tunnel (built in milestone 14 with quick and named Cloudflare tunnels; see design updates O); trusted local HTTPS with a local CA (mkcert style) on the proxy; per-project Quick commands in the ··· menu (for example `php artisan migrate`, `wp cache flush`) run in the project terminal; profiling with xhprof or SPX; search services that run natively on Windows (Meilisearch, Typesense) instead of Solr or Elasticsearch; a Python runtime for Django or FastAPI projects; optional hosts-file entries through an elevated one-shot helper. (System-wide local domains through a DNS server and an NRPT rule were built in milestone 10; still to check: Windows Home and port 53 conflicts with Docker or WSL.) Not planned: Varnish and Memcached, which have no maintained native Windows builds.

**Screen designs**

Every screen and popup of the MVP is drawn in `design/screens/` (listed in [design/INDEX.md](../design/INDEX.md)), grouped in four numbered rows. Build the egui screens to match them; the list below is the text version, so the work never depends on reading the pictures. Colours, fonts and sizes are in **Visual style** under UI rules. Example data in the designs (project names, ports, sizes) is illustrative only.

**1 · Projects**

- **1.1 Projects.** Title with a count line ("10 projects · 4 running · 1 crashed · 5 stopped"), a search box, and the one primary button **+ New project**. Below it a Services strip of chips (each database instance including stopped ones in grey, Web proxy, Mailpit, with a status dot and port) and a Manage link to Services. Hovering a row tints it; hovering a project name underlines it in blue with a small › after it (shown on docs-vite). Then the toolbar: status segmented control with counts, Filter button, and Sort at the right. Then the project list in one bordered box: a header row (Project, Runtime, Server, Status) and one 44-point row per project: chevron (when the row has details), status dot, name in SemiBold (opens the project page) with the domain beside it, runtime chip, server or framework chip, status word, and actions that depend on state: Running → Open, Stop, ···; Crashed → View log, Restart, ··· (row tinted red); Starting → View log, Stop, ··· (blue dot); Stopped → Start (blue outline), ···; Not set up → Open terminal, ···; Running in terminal → Open, Stop…, ···. An opened row shows its details below at full width, indented to the name: process chips (status dot, name in mono, port or state such as "done · before start" or "exit 1", workers, and a small Restart or View log), the error line of a crash, the Xdebug state, a suggestion bar or a warning. The list scrolls inside its box with the header fixed. A footer line shows the latest notable event, such as a crash with the automatic-restart count.
- **1.1b Projects · Node project starting.** The shop-next row right after its Node version changed from 22 to 24: blue dot, runtime chip Node 24, status "Starting", opened by itself with the line "Step 1 of 2 · reinstalling dependencies after the Node 22 → 24 change · 38 s" and process chips `npm ci` (running, elapsed time, View log) and `next dev :3000` (waiting for npm ci); actions View log, Stop, ···. Starting counts as Running in the status counts. The footer says what happens next.
- **1.1c Projects · filtered.** Toolbar: status segmented control `All 10 | Running 4 | Crashed 1 | Stopped 5` with Running selected, the **Filter** button with a blue badge "1", Sort at the right. Under the toolbar the active-filter row: chip "Runtime: PHP ×", Clear all, and "2 of 10 shown" at the right. The list shows joomla-demo and shop-api only.
- **1.1d Projects · Filter popup.** The Filter button is highlighted and a popup opens under it, aligned to its left edge, with three checkbox groups, each item with its project count: Runtime (PHP, then each installed PHP version indented under it, Node.js, Bun), Web server (Apache, Nginx), Template (Joomla, WordPress, Laravel, Next.js, Nuxt, Vite, Existing); a footer line "Same group: any of them. Different groups: all of them.", Clear all and **Done**. The popup does not close after each tick. The chip row and the list behind it update live ("6 of 10 shown").
- **1.1e Projects · many filters.** Ten choices are active (Filter badge "10"): the chip row wraps to two lines (Runtime: PHP 8.4, Runtime: PHP 8.3, Runtime: Bun, Web server: Nginx, Template: Laravel, WordPress, Nuxt, Existing), then a dashed "+2 more" chip that opens the popup, then Clear all; "4 of 10 shown" at the right. The list below starts lower and shows the four matching projects.
- **1.1f Projects · maximised.** The same screen at 1600 × 900: sidebar unchanged; header, Services strip, toolbar and list stretched to the full width. The list gains two columns, **Port** (the backend or app port) and **On start** (the long-running command, "—" when none), and the rest of the extra width goes to the name and domain. Three rows are open to show process chips wrapping on one line.
- **1.1g Projects · Blank projects.** Six rows, the first four showing the new states, each opened by itself. **landing**, Not set up: dashed row border, dashed grey dot, chips Node 24 and Blank, Open terminal and ···; its details show "Empty folder. Open a terminal and run a setup tool, e.g. `npm create astro@latest .`" and **Set start command** (opens 1.5). **docs-site**, Not set up with package.json found: chips Node 24 and Astro; its details are a blue suggestion bar "package.json found · Astro detected. Suggested start command: `npm run dev -- --port 4322 --host 127.0.0.1`" with **Use this** (primary) and **Edit** (opens 1.5 prefilled). **bun-api**, status "In terminal": dashed green dot, Open, Stop…, ···; details "Started from a terminal · bun.exe PID 18240 · :3004 · logs are in that terminal". **vite-lab**, In terminal on the wrong port: row tinted amber, details "Listening on :5173, not on its port :3005, so vite-lab.localhost can't reach it. Fix start command". Then a normal running and a stopped project. Status counts treat In terminal as Running and Not set up as Stopped; the footer summarises the warnings.
- **1.1h Projects · first run.** (Changed by design updates U.) "No projects yet"; Nginx is already installed by 0.1 and the Web proxy starts when that install finishes, so the Services strip shows "Web proxy · :80" running; the list area is an empty state with hatching and the **Install the basics** box: PHP 8.4.15 NTS x64 (32 MB), Node.js 24.11.0 LTS (31 MB), MySQL 8.4.7 (260 MB), none ticked; footer "Nothing ticked yet" and Choose versions…; ticking shows the total and **Install N components**. The footer line welcomes the user and shows the data and projects folders.
- **1.2 Project ··· menu.** A popup menu under the ··· button in four groups, each item with a small hint on the right: Open folder (Explorer), Open in editor (the editor from Settings), Open terminal here (the shell it will use, e.g. "pwsh 7"), Copy activate command ("any terminal"); Copy URL (the domain), Copy internal URL (127.0.0.1:port), Open by port (127.0.0.1:port), View logs; On start commands…, Reinstall dependencies, Project settings…, Reassign ports; Delete project… in red. The menu is drawn above the project list, not inside it.
- **1.2b Project ··· menu near the bottom.** The menu of a row near the bottom of the visible list (wp-test, highlighted) opens upward, because there is no room below. The menu is drawn above everything else and can extend past the top of the list area; it is never clipped by the list and never adds a scrollbar. See Popups and dropdowns under UI rules.
- **1.3 Project page · PHP tab.** Full screen: back button, the project name as the title, a status line (state, domain, folder), and the project's actions at the top right (Open, Stop, ··· for a running project). Tabs on the left: Logs, General, Runtime, PHP, Node, Environment, Proxy, Behaviour (contents in Project menu and Project settings above); a tab can show a hint such as "3 changed" or, for Logs, a red "exit 1". The PHP tab starts with the Xdebug box (switch, "Xdebug 3.4 · step debugging on", a line with port 9003 and "path mapping not needed", Copy VS Code launch.json, PhpStorm help), then a table: setting, value for this project, default, and a "changed" chip with Reset or an "auto" chip; then the "Kept in step for you" note and Open php.override.ini. Footer: unsaved-change count, "saving restarts php-cgi and Apache for this project only", Cancel and **Save and restart**.
- **1.3b Project page · Runtime.** The Runtime tab while switching a running project from Apache to Nginx: rows for PHP, Web server (Apache | Nginx and a version dropdown) with a "changed" chip and Undo, Node.js, Ports (backend and php-cgi), PHP workers; each row has a one-line hint of what a change restarts. A warning box explains that Nginx does not read `.htaccess` and where custom rules go. Footer: "saving stops Apache and starts Nginx 1.30.8 on :8080 for this project only".
- **1.3c Project page · Runtime of a Node project.** Tabs without PHP (Logs, General, Runtime, Node, Environment, Proxy, Behaviour). Rows: Runtime (Node.js | Bun and a version dropdown, "changed" chip, hint with the old version and whether `engines.node` is satisfied), Package manager (detected chip and the lockfile it came from), Dev command (with `{port}`), Backend port. A warning box for a major version change explains the reinstall with `npm ci` and that open terminals keep the old Node. The project is not running, so the button is Save.
- **1.3d Project page · Logs tab.** shop-next after its crash: header with a red dot and "Crashed", actions **Restart** (primary) and ···; the Logs tab selected with a red "exit 1" hint. Source picker: All, `npm install` (grey dot, "done · before start"), `next dev` (red dot, "exit 1", selected). Second line: `<data>\logs\shop-next\app.log · 1.2 MB · crashed 2 minutes ago`, then Follow, Clear, Open file ▾ (current file or a rotated one: app.1.log, app.2.log), Show in folder. Then the amber Hint box ("The app tried ::1:3307. MySQL listens on 127.0.0.1 only…") and the dark log panel filling the rest of the page. No Save footer.
- **1.3e Project page · Logs tab with many processes.** shop-api (Laravel on PHP 8.4 and Nginx) running six processes: the source picker wraps to two lines (All "6 running" selected, `nginx :8081`, `php-cgi 8.4 :9101`, `npm run dev vite :5174`, `queue:work`, `schedule:work`, `reverb:start :8090`). Second line: "All processes · merged by time · \<data>\\logs\\shop-api", Follow, Clear, Show in folder. The log panel shows lines from all six with coloured prefixes (vite, reverb, nginx, php, queue, sched); a PHP warning line is red. The same project in the list (1.1f) shows six process chips wrapping inside its opened row.
- **1.3f Project page · Behaviour.** docs-vite (Node 24, Vite, running) with the Behaviour tab open. Rows in one box: **Run app processes in** with the segmented control PenDevo (logs) | Terminal window (Terminal window selected, "changed" chip and Undo) and a hint of what it means; **Window**: the shell chip ("pwsh 7 from Settings → Terminal") and the checkbox "Keep the window open after the app exits, so the error stays readable"; **After a crash**: "Restart automatically" disabled with the reason; **When PenDevo opens**: "Start this project" with a hint that it opens the window too. Footer: "1 unsaved change · saving stops vite here and starts it again in a terminal window", Cancel, **Save and restart**.
- **1.3g Project page · Logs tab in Terminal window mode.** docs-vite after saving 1.3f. Source picker: `npm run dev` with a dashed green dot and "terminal window" (selected), `npm ci` "done · 2 days ago". A line: "The install step (npm ci) still runs in PenDevo, so its log is here." The panel area is an empty state with hatching and a white box: "Running in its own terminal window", the window title, shell, PID and port, "Closing the window stops the app", **Bring window to front** (primary) and **Show logs here instead**. The Logs tab hint reads "terminal".
- **1.4 New project.** Modal: template grid (Blank, Joomla, WordPress, Laravel, Next.js, Nuxt, Vite, Existing folder; the selected one has a blue border and tint); Name, Folder with Browse, Domain with a fixed suffix (`.localhost`, or the one set in Settings), Aliases (optional), then one field per row, full width, with the picked build's version in grey beside it: PHP version (installed and downloadable versions) or Node/Bun version, Web server segmented Apache | Nginx, then its Version dropdown on its own row (installed versions first, then downloadable ones; folder names in full), Backend port (Auto with the port it will use); the **On start** summary line with Edit; two info boxes (Database: managed in Databases; Mail: goes to Mailpit on :1025); a template note (for Joomla: downloaded from GitHub, then open the domain to run the installer). Footer: Cancel, **Create project**.
- **1.4b New project · Blank with Node.js.** The Blank tile is selected. A **Runtime** segmented control PHP | Node.js | Bun sits where PHP version was. With PHP the form is the same as 1.4 (PHP version, Web server, Version, Backend port, one per row). With Node.js or Bun it shows a Version select and **App port** (Auto with the port it will use), and no web server fields. The On start line reads "Nothing yet · PenDevo suggests one when package.json appears". A checkbox **Open a terminal in the folder after creating** (on by default, remembered) and a note: PenDevo creates an empty folder and opens a terminal with that runtime on PATH; run any setup tool there (for example `npm create astro@latest .`); the project shows Not set up yet until it has a start command. The primary button reads **Create and open terminal** when the box is ticked, **Create project** when not. The modal body scrolls if it is taller than the window.
- **1.5 On start commands.** Modal titled with the project name: the folder and which of composer.json and package.json were found; "Install before start" checkboxes (composer, npm or bun) with the lockfile each one watches; "Processes" as checkboxes of package.json scripts with their command text; + Custom process; footer note, Cancel, **Save**.
- **1.6 Delete project.** Modal: "This removes \<name> from PenDevo", plus "It is running, so it is stopped first" when it runs. Two boxes: Deleted (project settings and on start commands, proxy route, generated config in `etc\<name>`, logs in `logs\<name>`) and Kept (code folder, all databases). Type the name to confirm; Cancel and a red **Stop and delete** (or Delete project when stopped).

**2 · Databases**

- **2.1 Databases.** Left list of instances grouped by engine (MySQL, Cache) with name, address and state, and + Add instance. Right: the selected instance header (version, address, disk size, data folder), "Start when PenDevo opens", Root password, Config (opens Instance config, 2.8; see design updates L), Log (opens the Service log dialog, 3.4), Restart, Stop. A Databases table (name, size, last backup; Copy URL, Copy .env, Backup, Drop) with Import… (2.7) and + Create database. A Users table (user, access; root → Set password; normal users → Edit access, Reset password, Delete; `pendevo_admin` → "Can't be changed") with + Create user. A connection string line with Copy, Adminer and HeidiSQL, and the hint to use 127.0.0.1, not localhost.
- **2.2 Add database instance.** Engine segmented: MySQL and Redis enabled (MariaDB, PostgreSQL, MongoDB and Meilisearch are enabled since design updates J, N, AI and AO; the first MongoDB instance also downloads MongoDB Shell). Name, Version (installed versions), Port (Auto), Start when PenDevo opens (unticked by default), a note about first start and `pendevo_admin`. Cancel, **Add instance**.
- **2.3 Create database.** Instance, Database name (lowercase, digits, underscores), Character set (utf8mb4), Collation (utf8mb4\_unicode\_ci), "Create a user for this database" with User and a generated Password (New, Copy) and a note on its rights. Cancel, **Create database**.
- **2.4 Create user.** Instance, User name, Password (New, Copy), checklist of databases with "All databases, including new ones", Privileges (only "All privileges on the ticked databases" in the MVP), a note on the SQL it runs. Cancel, **Create user**.
- **2.5 Edit access.** Title "Edit access · \<user>": user summary with Reset password; the database checklist where each row can show "has access", "will grant" or "will revoke"; Privileges; an "On save" box listing the GRANT and REVOKE statements; note that open connections keep old rights. Cancel, **Save changes**.
- **2.6 Reset password.** User and instance; radio Generate a new password / Set my own password; New password (New, Copy); warning that projects using this user must update their config; a "Root password forgotten?" box with Recover root. Cancel, **Reset password**.
- **2.7 Import into a database.** Instance and target database side by side; Source as two choices, A file (path with Browse) or A PenDevo backup (newest backup with size and how many more exist); the two options above (back up first, drop all tables); a progress area with the file name, MB read of total, percentage, bar and a status line that lists collation changes. Cancel and **Import**. The Databases card (2.1) gains an Import… button beside + Create database, and the connection box gains Adminer and HeidiSQL buttons.
- **2.8 Instance config.** Not in the first spec: see design updates L.

**3 · Services and Components**

- **3.1 Services.** The page itself never scrolls. Web proxy card on one row: status, name with a Running chip, one summary line (listen address, `*.localhost`, route count, engine and last reload), a Start when PenDevo opens checkbox under the summary, and the buttons Open localhost, Reload, Config (opens the proxy config folder), Log (opens 3.4), Stop. Mailpit card on one row (SMTP and inbox addresses, message count, Start when PenDevo opens, **Open inbox**, Log, Restart, Stop). Nothing else: the space below the two cards stays empty. Project processes are started, stopped and watched on the Projects screen.
- **3.2 Components.** "Downloaded into bin" and when version lists were checked; Check for new versions; + Install component. Groups PHP, Web servers, Databases, JavaScript and tools; each row: name and version, a note (used by N projects, end of life, LTS, runs instance X), and Installed + Remove, Install, or download progress with Cancel. Footer note: Remove is blocked while a project uses that version; extra versions can be added in `catalog.extra.json`.
- **3.3 Install component.** Component tabs (PHP, Apache, Nginx, MySQL, Redis, Node.js, Bun, Mailpit, Composer), the source and check time, a version list (Installed, build such as "NTS x64", End of life), "Install the CA bundle too" for PHP, a progress area (file name, percent, then the steps verify, unzip, check). Cancel, **Install \<name> \<version>**.
- **3.4 Service log.** A large dialog (860 × 560) over Services for a shared service, here the Web proxy: status dot, title "Web proxy log", a line with engine, address and uptime, Follow new lines, Clear view and a close button; tabs per file (access access.log, errors error.log) with size, Open file and Show in folder; then the dark log panel, scrolling inside itself. The same dialog opens from Log on Mailpit (Services) and on each database instance (Databases 2.1, beside Root password).

**4 · App**

- **4.1 Settings · General.** The title, Reset and **Save** (greyed out while nothing is changed), and the tab row General | New projects | Web and domains | Ports and network with General open. Group General: Data folder, Projects folder, Restart projects that were running when PenDevo closed, When the window is closed, Terminal: Auto (pwsh 7 → PowerShell → cmd) or one of the three, with a hint of what Auto found. Group Editor and logs: Editor for code and logs, max size of one log file, and the links Open PenDevo log, Show logs folder, Copy diagnostics, Check for updates and Clean up orphans.
- **4.1b Settings · New projects.** Group Default builds (PHP, Web server, Node.js, Apache version, Nginx version, Bun), one per row with the full folder name and its version and build in grey; group PHP defaults (memory\_limit, upload\_max\_filesize, max\_execution\_time, date.timezone, display\_errors). memory\_limit is changed, so the tab shows the blue dot.
- **4.1c Settings · Web and domains.** Group Web proxy and domains (proxy port 80, Proxy Nginx, domain suffix, `.localhost` by default; a custom one adds the DNS part: server and Windows rule state, Set up / Remove, the command with Copy); group Local HTTPS (HTTPS port, Set up HTTPS / Remove, see design updates M); group Sharing (design updates O).
- **4.1d Settings · Ports and network.** Group Port ranges (first port for project web servers 8080, Node apps 3000, PHP FastCGI 9100, MySQL 3307, Redis 6380, Mailpit 1025 / 8025) and group Network (HTTP proxy for downloads). A wrong HTTPS port on Web and domains shows that tab's red dot and the message naming the tab, with Save disabled.

## Instructions for Claude Code

This document is the spec for PenDevo. Implement it milestone by milestone; every numbered rule below is a requirement.

1. Read the whole document before the first change. When a rule drives a change, name its section in the commit message.
2. Work through the milestones in order. Do not start the next one until the current one meets its "done when" check.
3. After every change run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. Fix every failure before moving on.
4. Use only the crates listed in Stack and project setup. Ask before adding or upgrading one.
5. Keep all `unsafe` and Win32 calls in `crates/core/src/platform/windows/` (the `platform::windows` module).
6. For every bug: first add a failing test (usually with `fakesvc`), then fix it.
7. Ask before deleting files, changing the folder layout under `PENDEVO_HOME`, or breaking a rule in this document.
8. The earlier prototype (`pxdev.zip`, Slint UI) may be reused for the catalog, config templates and scaffolding. Its process layer does not meet the process-creation and state-machine rules and must be rewritten.
9. Screen numbers (1.1, 1.2b, 2.3, ...) refer to the boards in the design canvas and to the list in Screen designs. When the written text and a picture disagree, the text wins; mention the difference in your summary.
10. Example data in the designs (project names, ports, sizes, PIDs) is not real; never hard-code it.
11. At the end of each milestone, write a short summary: what was built, which "done when" checks pass, what was measured (size, build time), and anything in this document that turned out to be wrong or unclear.

**Design files and the preview loop.** The repository holds `docs/pendevo-mvp-spec.md` (this spec) and `design/` (one HTML file per screen, `INDEX.md`, `tokens.json`, `render.ps1`). Before building a screen, open its row in `design/INDEX.md`, read its description under Screen designs, then its HTML file for exact strings, colours and sizes. `crates/app/src/ui/theme.rs` must match `design/tokens.json`.

- Build with `--features design-preview` to get `crates/app/src/dev/`: `fixtures.rs` holds the same sample data as the design screens (10 projects; shop-next crashed; shop-api with nginx, php-cgi 8.4, npm run dev, queue:work, schedule:work, reverb:start; docs-vite, api-bun; MySQL 8.4 running, MySQL 8.0 and Redis stopped; Web proxy and Mailpit running) as a fake `Snapshot`, so no real service is started.
- `pendevo.exe --preview <screen> --screenshot <file.png>` opens that screen (for example `1.3d`, a dialog or popup included) with the fixtures at the screen's size (1100×640, or 1600×900 for 1.1f), waits two frames, saves a screenshot with `ViewportCommand::Screenshot` and exits.
- After finishing a screen, render the design with `design\render.ps1 -Only <screen>` (Microsoft Edge headless, no extra install), take the preview screenshot, compare both images and fix differences in layout, text and colour. The spec text wins over the HTML, and the HTML over the picture.
- The `design-preview` feature and the `dev/` module are never part of a release build.

| # | Milestone | Done when |
| --- | --- | --- |
| 1 | Workspace, `platform::windows` (Job Object, `CreateProcessW` wrapper), `fakesvc` | Tests pass: grandchildren die on stop; killing the test runner leaves no child process |
| 2 | Service state machine and supervisor | Every transition unit-tested; double start, stop during start and a crash loop (stops after 3) pass with `fakesvc` |
| 3 | Catalog and installer (download, verify, unzip) | PHP, Apache and MySQL install into `bin/` on Windows |
| 4 | Project model, database instances, databases, users and access (incl. pendevo\_admin, root recovery), ports, config generation | Snapshot tests for `httpd.conf`, `nginx.conf`, `php.ini`, `my.ini`; port reassign works |
| 5 | Real services: PHP with Apache or Nginx, MySQL, Redis, Mailpit, Node/Bun, the Web proxy, project commands (dependency install before start, long-running processes, log tailing with ANSI colours) | Nightly test serves a PHP page through both web servers and through \`\<name>.localhost\` on the proxy; MySQL keeps data across restart; a Next.js folder without node\_modules installs and serves on its port with one Start, and hot reload works through the domain |
| 6 | Project templates: blank (PHP, Node.js or Bun), Joomla, WordPress, Laravel, Next.js, Nuxt, Vite, existing folders | Each template creates a project that starts and serves its home page on Windows; the Joomla and WordPress installers reach their database step, and finish with a database and user created in Databases |
| 7 | egui UI: every screen and dialog in Screen designs (1.1–4.1), the Theme and pen helpers, fonts and icons | Manual run on Windows covers every item in MVP features; `egui_kittest` snapshot tests for each screen |
| 8 | Crash safety and orphan recovery | App killed from Task Manager leaves nothing running; re-attach works |
| 9 | Release hardening | Every item in the release checklist is ticked |

## Stack and project setup

One Rust workspace builds one `pendevo.exe` that needs nothing installed on the user's machine.

| Area | Choice | Notes |
| --- | --- | --- |
| Language | Rust stable, target `x86_64-pc-windows-msvc` | Dev machine needs Visual Studio Build Tools: "MSVC C++ x64/x86 build tools" and "Windows 11 SDK" |
| UI | `egui` + `eframe`, `glow` (OpenGL) renderer | The only renderer; `wgpu` was dropped because a fast window resize froze the window and it made the exe larger |
| Font | Noto Sans (Regular, SemiBold), Noto Sans Mono; embedded | SIL Open Font License; ship `OFL.txt` with the release |
| UI extras | `egui_extras` (tables), `rfd` (folder picker), `egui-notify` (toasts), `egui-phosphor` (icon font) | Tray icon (`tray-icon`) comes later, not in the MVP |
| Windows API | `windows-sys` | Only inside `platform::windows` |
| HTTP | `ureq` (blocking, rustls) | Called from worker threads only |
| Archives | `zip` with the `deflate` feature only | Avoids C dependencies |
| Data | `serde`, `serde_json`; `sha2` (download checks), `getrandom` (generated passwords), `flate2` (gzip database backups), `vte` (ANSI parsing for logs) | Projects, catalog, runtime state as JSON |
| Errors | `thiserror` in core, `anyhow` at the app edge | See Rust coding rules |
| Logging | `tracing`, `tracing-subscriber`, `tracing-appender` | One app log plus one log per service |
| Tests | `insta` (config snapshots), `egui_kittest` (UI), `fakesvc` (own crate) | See Testing strategy |

Pin `egui`, `eframe`, `egui_extras` and `windows-sys` with exact versions (`=x.y.z`) chosen at project start, and commit `Cargo.lock`. egui is still 0.x and breaks APIs between releases.

**Layout**

```
pendevo/
  Cargo.toml                    workspace
  rust-toolchain.toml           pinned toolchain
  .cargo/config.toml            static C runtime, rust-lld
  .github/workflows/release.yml build on tag, draft release
  README.md                     SmartScreen guide, *.localhost results
  CLAUDE.md                     short guide for Claude Code: read the spec and design/INDEX.md first
  docs/pendevo-mvp-spec.md      this spec, exported as Markdown (the claude.ai doc stays the source)
  design/                       screens/*.html, INDEX.md, tokens.json, render.ps1, README.md (png/ not committed)
  assets/
    fonts/                      NotoSans-Regular/SemiBold, NotoSansMono-Regular, OFL.txt
    lib/pendevo-dns.cjs         Node preload, copied to <data>\lib on start
    templates/                  nginx-proxy.conf, nginx-site.conf, httpd.conf, php.ini, my.ini (include_str!)
    catalog.json                component versions, URLs, SHA-256
  crates/core/src/              no UI code, no egui dependency
    lib.rs
    api.rs                      Snapshot (read by the UI) and Command enum (sent by the UI over a channel)
    paths.rs                    <root>, <data>, fallback to %LOCALAPPDATA%, path warnings
    settings.rs                 settings.json
    project.rs                  projects\<name>\project.json (serde), exact versions
    single_instance.rs          one PenDevo at a time
    ports.rs                    reserve, check by binding, owner PID (GetExtendedTcpTable)
    commands.rs                 package.json scripts, On start commands, install steps
    templates.rs                Blank, Joomla, WordPress, Laravel, create-next-app, nuxi, Vite, Existing folder
    xdebug.rs                   matching DLL download, php.ini lines
    process/
      env.rs                    environment block, PATH order, PHPRC, NODE_OPTIONS merge
      spawn.rs                  CreateProcessW, JOB_LIST, handle list, log file handles
      job.rs                    Job Objects
      stop.rs                   graceful stop, then terminate the job
      supervisor.rs             state machine per service, restart rules
      external.rs               Running in terminal: TCP table + process tree
      terminal.rs               Open terminal here, Terminal window mode, activate scripts
    services/
      php_cgi.rs  apache.rs  nginx.rs  node.rs  mysql.rs  redis.rs  mailpit.rs
      proxy.rs                  routes, reload queue, nginx -t / reload / reopen
    logs/
      tail.rs  clean.rs  buffer.rs  rotate.rs  hints.rs
    catalog/
      download.rs  verify.rs  install.rs
    detect/
      framework.rs              package.json -> suggested start command and port flag
      runtime.rs                .nvmrc, engines.node, lockfile -> package manager
    databases/
      admin.rs  import.rs  backup.rs  tools.rs (Adminer, HeidiSQL)
    power.rs                    pause and reset timers across sleep
    diagnostics.rs
    update_check.rs
  crates/core/tests/            integration tests with fakesvc
  crates/app/src/
    main.rs                     eframe::run_native, fonts, window persistence
    app.rs                      Page enum, routing, keyboard shortcuts
    dev/                        only with --features design-preview
      fixtures.rs               the sample data shown in design/screens (a fake Snapshot)
      preview.rs                --preview <screen> --screenshot <png>
    ui/
      theme.rs  pen.rs  fonts.rs
      sidebar.rs
      notifications.rs          toasts (egui-notify), taskbar flash
      closing.rs                "Stopping services" view on exit
      system_events.rs          WM_POWERBROADCAST, WM_QUERYENDSESSION
      widgets/
        log_view.rs             show_rows, cached ANSI galleys, line selection
        list_columns.rs  chip_row.rs  popup.rs  segmented.rs  empty_state.rs
        services_strip.rs  hint_box.rs  suggestion_bar.rs  project_menu.rs
      pages/
        projects/               list.rs  row.rs  filter.rs  first_run.rs   (1.1 to 1.1h, 1.2)
        project/                header.rs  logs.rs  general.rs  runtime.rs  php.rs  node.rs
                                env.rs  proxy.rs  behaviour.rs           (1.3 to 1.3g)
        databases.rs            (2.1)
        services.rs             (3.1)
        components.rs           (3.2)
        settings.rs             (4.1)
      dialogs/
        new_project.rs (1.4, 1.4b)  on_start.rs (1.5)  delete_project.rs (1.6)
        add_instance.rs (2.2)  create_database.rs (2.3)  create_user.rs (2.4)
        edit_access.rs (2.5)  reset_password.rs (2.6)  import_database.rs (2.7)
        install_component.rs (3.3)  service_log.rs (3.4)
        start_conflict.rs  stop_external.rs  recover.rs  port_conflict.rs  confirm.rs
  crates/fakesvc/src/main.rs    test helper binary
```

**Boundaries.** `core` has no egui dependency and owns every Windows API call, file and process. `app` only reads the latest `Snapshot` and sends `Command`s over a channel; it never calls Windows APIs for services itself (window-level calls such as `FlashWindowEx`, `SetForegroundWindow` and power messages are the exception and live in `ui/`). Each UI file starts with a comment naming the design screens it draws (for example `// 1.3d, 1.3e`). `confirm.rs` is the one confirmation dialog used for Drop database, Delete user, Reinstall dependencies and Reassign ports.

**Data folder at run time** (`<data>` = `<root>\data` or the fallback):

```
<data>\
  settings.json                 app settings (also the window rect if eframe has no persistence_path)
  projects\<name>\              project.json, activate.ps1, activate.cmd
  bin\<component>\<version>\    downloaded components (php, apache, nginx, node, bun, mysql, redis, mailpit, composer, xdebug)
  bin\node\<version>\global\    NPM_CONFIG_PREFIX per Node version
  etc\<project>\                generated config (rewritten on every start); php.override.ini and nginx.override.conf (never rewritten)
  proxy\                        proxy nginx.conf and one route file per project
  data\<instance>\              database data folders, one per instance (for example data\mysql-8.4)
  backups\<instance>\           <db>-<yyyy-mm-dd-hhmm>.sql.gz
  logs\<project>\  logs\<instance>\  logs\proxy\  logs\pendevo.log
  run\                          PID files, <project>-<process>.exit files, job bookkeeping
  lib\pendevo-dns.cjs           Node preload
  (eframe storage)              window size, position and maximised state via persistence_path
```

**Build settings**

```toml
# .cargo/config.toml
[target.x86_64-pc-windows-msvc]
# no Visual C++ Redistributable needed on user machines
rustflags = ["-C", "target-feature=+crt-static"]
# faster links while iterating (rust-lld ships with rustup)
linker = "rust-lld.exe"

# Cargo.toml (workspace): a panic anywhere ends the app, so Job Objects kill all services
[profile.dev]
panic = "abort"

# optimise dependencies in debug builds so egui stays smooth; our own crates stay fast to compile
[profile.dev.package."*"]
opt-level = 2

[profile.release]
panic = "abort"
lto = "thin"
codegen-units = 1
strip = true
```

The app crate sets `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so release builds open no console window.

**Expected size and build time.** These are estimates; measure them at the end of milestone 1 and again at milestone 7, and note the numbers in the README. If `rust-lld` causes link errors with the pinned toolchain, remove that line and keep the default MSVC linker.

| What | Expected |
| --- | --- |
| `pendevo.exe` (release, stripped) | About 13 MB (measured in roadmap step 26.6): egui with glow, fonts about 1.5–2 MB, HTTP/TLS, zip and the rest, PenDevo's own code. |
| Debug build, first time | about 1.5–3 minutes on an 8-core machine |
| Debug build after changing one screen | about 5–15 seconds, mostly linking |
| Release build, first time | about 4–8 minutes |
| Release build after a change | about 1–3 minutes (LTO runs again) |
| Windows CI | about 8–15 minutes cold, 3–6 minutes with a cargo cache |

Use debug builds day to day and release builds only for testing a release. Keep `core`, `app` and `fakesvc` as separate crates so a UI change never rebuilds the core. PenDevo draws with the `glow` (OpenGL) renderer only; `wgpu` is not built in.

**CI and release**

The repository lives on GitHub. CI only builds: one workflow, `.github/workflows/release.yml`, runs on `windows-latest` when a tag `v*` is pushed or when started by hand from the Actions tab. It does not run fmt, clippy or tests; those run on the dev machine. A manual run can tick "run\_tests" to run `cargo test --workspace` once on CI.

- The app crate in `crates/app` has `[package] name = "pendevo"`, so the binary is `pendevo.exe` and the workflow builds it with `cargo build --release --locked -p pendevo`.
- `rust-toolchain.toml` at the repository root pins the Rust version (and lists the `rust-lld` component if used); CI installs exactly that toolchain.
- `Cargo.lock` is committed; `--locked` makes CI fail instead of silently updating crates.
- Output: `pendevo-<tag>-windows-x64.zip` (`pendevo.exe`, `OFL.txt`, `LICENSE`) and `pendevo-<tag>-windows-x64.sha256.txt`, uploaded as a build artifact and, for tags, attached to a **draft** GitHub Release.
- Releases are not code-signed in the MVP. Before publishing a draft release, upload `pendevo.exe` to VirusTotal; if any engine flags it, report the false positive to that vendor (and to Microsoft Defender) first. The README explains that Windows SmartScreen shows "Windows protected your PC" for unsigned apps and that users can check the SHA-256 from the release, then choose More info → Run anyway. Signing can be added later without changing the code.

```yaml
# .github/workflows/release.yml
name: Build

on:
  push:
    tags:
      - "v*"
  workflow_dispatch:
    inputs:
      run_tests:
        description: "Also run cargo test (optional, off by default)"
        type: boolean
        default: false

permissions:
  contents: write

env:
  CARGO_TERM_COLOR: always

jobs:
  build:
    runs-on: windows-latest
    timeout-minutes: 45
    steps:
      - uses: actions/checkout@v4

      - name: Install Rust (from rust-toolchain.toml)
        shell: pwsh
        run: rustup toolchain install

      - uses: Swatinem/rust-cache@v2

      - name: Run tests (only when asked)
        if: ${{ github.event_name == 'workflow_dispatch' && inputs.run_tests }}
        run: cargo test --workspace --locked

      - name: Build release
        run: cargo build --release --locked -p pendevo

      - name: Package
        shell: pwsh
        run: |
          $version = if ($env:GITHUB_REF_TYPE -eq "tag") { $env:GITHUB_REF_NAME } else { "dev-$($env:GITHUB_SHA.Substring(0,7))" }
          $folder = "pendevo-$version-windows-x64"
          New-Item -ItemType Directory -Path $folder | Out-Null
          Copy-Item target/release/pendevo.exe $folder/
          Copy-Item assets/fonts/OFL.txt $folder/
          if (Test-Path LICENSE) { Copy-Item LICENSE $folder/ }
          Compress-Archive -Path "$folder/*" -DestinationPath "$folder.zip"
          $exeHash = (Get-FileHash "$folder/pendevo.exe" -Algorithm SHA256).Hash.ToLower()
          $zipHash = (Get-FileHash "$folder.zip" -Algorithm SHA256).Hash.ToLower()
          "$exeHash  pendevo.exe`n$zipHash  $folder.zip" | Out-File -Encoding ascii "$folder.sha256.txt"
          "FOLDER=$folder" | Out-File -Append -Encoding ascii $env:GITHUB_ENV

      - uses: actions/upload-artifact@v4
        with:
          name: ${{ env.FOLDER }}
          path: |
            ${{ env.FOLDER }}.zip
            ${{ env.FOLDER }}.sha256.txt

      - name: Create draft release
        if: ${{ github.ref_type == 'tag' }}
        uses: softprops/action-gh-release@v2
        with:
          draft: true
          files: |
            ${{ env.FOLDER }}.zip
            ${{ env.FOLDER }}.sha256.txt
```

**Font setup**

Embed two OFL font families from Google Fonts (Noto), both with Vietnamese glyphs: Noto Sans for all UI text and Noto Sans Mono for logs and code. Use the **static** `NotoSans-Regular.ttf` and `NotoSans-SemiBold.ttf` (the hinted TTFs of notofonts.github.io), not the variable font. Load them before the first frame:

```rust
use std::sync::Arc;
use egui::{FontData, FontDefinitions, FontFamily};

/// Family for titles, names, labels and table headers (Noto Sans SemiBold).
pub const BOLD: &str = "bold";

fn add_font(fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]) {
    fonts
        .font_data
        .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
}

fn setup_fonts(context: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    add_font(&mut fonts, "noto-sans", include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf"));
    add_font(&mut fonts, "noto-sans-semibold", include_bytes!("../../../assets/fonts/NotoSans-SemiBold.ttf"));
    add_font(&mut fonts, "noto-mono", include_bytes!("../../../assets/fonts/NotoSansMono-Regular.ttf"));

    // All UI text: Noto Sans first; egui's built-in fonts stay as fallback for symbols
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "noto-sans".to_owned());

    // Logs, paths, ports and commands
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "noto-mono".to_owned());

    // Titles, names and labels (weights 600 and 700)
    fonts.families.insert(
        FontFamily::Name(BOLD.into()),
        vec!["noto-sans-semibold".to_owned(), "noto-sans".to_owned()],
    );

    // Phosphor icons as glyphs, added after the text fonts in the Proportional family.
    // Use the variant API of the pinned egui-phosphor version.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

    context.set_fonts(fonts);
}
```

Call it from the `eframe::run_native` creation closure. If the pinned egui version stores `FontData` without `Arc`, drop the `Arc::new`. Test typing Vietnamese with Unikey and EVKey in every text field during milestone 7.

## Architecture principles

The core owns all state; everything else only asks and listens.

1. **One source of truth.** The Rust core holds the status of every project and service. The UI never decides status on its own; it renders what the core reports.
2. **The unit is the service, not the project.** Each service (php-cgi, apache, nginx, a project process, a MySQL or Redis instance, Mailpit, the Web proxy) has its own state, its own lock, its own Job Object and its own log files. A project is a group of services started and stopped together; database instances, Mailpit and the proxy belong to no project.
3. **Plain data in, plain data out.** Projects, catalog and runtime state are serde structs saved as JSON. No hidden global state, no singletons outside the `Core` struct.
4. **Generated config is disposable.** Files under `etc/<project>/` are rewritten on every start from the project settings. Users change settings, never generated files.
5. **Slow work never runs under a lock.** Preparing config, initializing MySQL, waiting for ports and graceful shutdown happen outside locks; only the short spawn/attach step holds one.
6. **Platform code is isolated.** Everything Windows-specific (Job Objects, `CreateProcess`, handle lists, error mode) lives in one `platform::windows` module with a small, tested API.

## Service state machine and concurrency rules

Every service moves through five states, and only the transitions drawn below are legal.

A service starts again only after its process has exited:

```mermaid
stateDiagram-v2
    Stopped --> Starting: start
    Starting --> Running: port answers
    Running --> Stopping: stop or restart
    Stopping --> Stopped: process exited and ports free
    Starting --> Crashed: exits during start
    Running --> Crashed: unexpected exit
    Crashed --> Starting: auto-restart (max 3/min) or user Restart
```

1. **One lock per service.** All commands and watcher reports for a service go through its own `Mutex`. Different services and projects run in parallel; two commands on the same service never do.
2. **One transition function.** All state changes go through a single `fn apply(&mut self, event) -> Result<Transition, Illegal>`. Repeating a request is a no-op (start while `Running`, stop while `Stopped`); a conflicting one is rejected (restart while `Starting`).
3. **Generation counter.** Each spawn increments `generation`; the exit watcher captures it at spawn time. An exit report whose generation is not current is ignored, so an old process can never change the state of its replacement.
4. **Stop intent flag.** `Stopping` is entered before any kill; an exit seen in `Stopping` means stopped, an exit seen in `Running` means crashed.
5. **Running means reachable.** `Starting` becomes `Running` only when the process is alive and its port accepts a connection (timeout per service: php-cgi about 10 s, MySQL 40 s, Node 60 s). A timeout is a crash with the reason "did not open port".
6. **Wait, do not poll.** One watcher per process blocks on its handle (`WaitForSingleObject`) and reports the exit code immediately.
7. **Project status is derived, not stored.** All services `Running` means the project is running; any `Crashed` means it shows a warning. Never keep a separate project flag that can disagree with its services.

## Process creation on Windows

Call `CreateProcessW` directly instead of `std::process::Command`, so every child is born inside its Job Object, writes its own logs, and inherits nothing it should not.

1. **One Job Object per service**, created with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Restarting one service kills only its tree; stopping a project kills all of its jobs; if the app dies, Windows closes the handles and kills everything.
2. **No escape window at start.** Create every child already inside its job by passing the job handle through `PROC_THREAD_ATTRIBUTE_JOB_LIST` in the `STARTUPINFOEXW` attribute list (Windows 10+). Do not use `CREATE_SUSPENDED` + `ResumeThread`: it does the same job but is also the first step of process hollowing, so antivirus heuristics watch it. Apache and Nginx spawn workers immediately, so the plain spawn-then-assign order can leak grandchildren.
3. **Allow grandchildren, never breakaway.** Do not set `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` or child-process restrictions: Apache, Nginx, php-cgi workers, npm, Next.js and Composer all need grandchildren, and they join the job automatically. Never set `BREAKAWAY_OK` or `SILENT_BREAKAWAY_OK`.
4. **The job handle is never inheritable or duplicated.** A child holding a copy keeps the job open, and kill-on-close silently never fires.
5. **Explicit handle inheritance.** Use `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` so the child inherits only its stdin/stdout/stderr handles, not sockets or files the app has open.
6. **Logs go straight to files.** Pass file handles (opened for append, inheritable only for this call) as stdout and stderr. The child writes its log without the app in the path, so a slow or crashed app can never block a service on a full pipe.
7. **No console windows.** Use `CREATE_NO_WINDOW`. Do not use `DETACHED_PROCESS` for console programs that need a console.
8. **Explicit environment block.** Build the full environment per service (PATH with the component's own directory first, PHPRC, PORT, project variables) instead of mutating the app's environment.
9. **Shell only when needed.** Node and Bun commands run through `cmd.exe /D /S /C "<line>"`, passed as a raw argument so quotes are not re-escaped. Native services are started directly.
10. **Never touch another process's memory or code.** PenDevo only starts, watches and stops programs it launched itself. These APIs and techniques are forbidden anywhere in the code, and Clippy's `disallowed-methods` / a CI-free grep check in `cargo test` must fail if they appear: `WriteProcessMemory`, `ReadProcessMemory`, `VirtualAllocEx`, `CreateRemoteThread`, `NtCreateThreadEx`, `QueueUserAPC`, `SetThreadContext`, `NtUnmapViewOfSection`, `SetWindowsHookEx`, `CREATE_SUSPENDED`, loading a DLL into another process, and reading browser or other apps' data with `CryptUnprotectData` (DPAPI is used only for PenDevo's own stored passwords). No packers (UPX), no obfuscation, no self-modifying or self-elevating code, no hidden or scheduled background tasks. The two exceptions to "never elevated": Settings › Web and domains › Set up and Remove of the DNS rule (custom domain suffix) start one visible `cmd.exe` running `reg.exe` and `sc.exe` through the UAC prompt, only after the user clicks, and only when the rule needs to change; and Terminal PATH › Remove from system PATH (design updates S) imports one `.reg` file with `reg.exe` the same way, only after the user clicks. PenDevo itself never runs elevated, and the user is shown how to do the same by hand. If antivirus scans flag it, the button is dropped and only the by-hand way is shown.
11. **Downloads look like what they are.** Components are downloaded only when the user presses Install, only over HTTPS from the official source listed in the catalog, checked against the published SHA-256 when one exists, and unpacked only under `<data>\bin\<component>\<version>\`. PenDevo never downloads or runs anything silently and never writes executables outside its own folders.

## Stop, restart and auto-restart

A stop is only finished when the process has exited and its ports are free.

1. **Mark intent before acting.** Set `stopping = true` on the service, then stop it. The exit watcher sees the flag and reports `Stopped`, not `Crashed`, and never auto-restarts it.
2. **Graceful first, then kill.** MySQL: `mysqladmin -uroot -h127.0.0.1 -P<port> shutdown`, wait up to 20 s, then terminate the job. Other services: terminate the job directly (they hold no data that needs a clean shutdown).
3. **Wait for exit, then for the ports.** After the kill, wait on the process handle, then poll each of the service's ports until a bind succeeds (up to about 5 s). Only then start the new instance.
4. **Restart = stop + start under the same lock.** No other command for that service can run in between.
5. **Auto-restart only where it is safe.** php-cgi and the project's Apache or Nginx restart automatically (they keep no data); a crashed MySQL does not (it may be corrupt or out of disk, and a loop hides that). Instead PenDevo tells the user and waits: a toast that stays until dismissed ("MySQL 8.4 stopped unexpectedly (exit code N). Check its log, then restart it." with **View log** and **Restart**), the MySQL chip in the Services strip turns red, the instance in Databases shows Crashed with the last error lines, Log and Restart, and if the window is not in front its taskbar button flashes (`FlashWindowEx`). App processes (npm, Bun) report the crash and wait for the user.
6. **Bound every retry.** At most 3 automatic restarts per 60 s per service. Past that, the service stays `Crashed` with the exit code and the last 20 lines of its log attached to the status.
7. **Stop in reverse start order.** Within a project: web server, then php-cgi, then the project's processes, so no request hits a half-stopped stack. On app exit: every project first, then the Web proxy, Mailpit, Redis and the MySQL instances (MySQL gracefully).

## Crash safety and orphan recovery

With the rules above, an app crash kills every service; the recovery steps below cover the rare cases that slip through.

**Make a crash a real exit**

- `panic = "abort"` in the release and dev profiles: a panic in any thread (including the watcher) ends the process, which closes the jobs. Without it, a dead watcher thread leaves services running unsupervised.
- A panic hook writes the message and backtrace to `logs/pendevo-crash.log` before the abort.
- `SetErrorMode(SEM_NOGPFAULTERRORBOX)` at startup, so the Windows Error Reporting dialog cannot keep a crashed app (and its jobs) alive.
- Single instance: a named mutex (for example `Local\\PenDevo-<root hash>`). A second instance shows the first window instead of starting a rival supervisor.
- Handle `WM_QUERYENDSESSION` / session end: stop MySQL gracefully before Windows logs off or shuts down.

**Recover what still slipped through**

- Persist a runtime file on every start and stop: for each service, its PID, its process creation time and its executable path.
- On launch, check each recorded PID. It belongs to us only if it is alive, its creation time matches and its executable is under `<data>\bin\` (PIDs are reused).
- Offer two actions: **Re-attach** (assign the running process to a new job and keep supervising; logs keep working because they go to files) or **Stop** (graceful for MySQL).
- When a port is busy at start and the owner's executable is under `<data>\bin\`, say "left over from a previous PenDevo session" with a Stop button, not a generic "port in use".
- A manual **Clean up orphans** command lists every process running from `<data>\bin\` that no job owns.

**Sleep and resume.** Sleep and hibernate freeze every process and resume it as it was; services, Job Objects, log files and the proxy need nothing special, and everything listens on 127.0.0.1, so a network change after resume does not matter. PenDevo only has to keep its own timers honest:

- Listen for `WM_POWERBROADCAST` on the main window. On `PBT_APMSUSPEND`: pause start timeouts, health checks and the automatic-restart window (php-cgi's three-restarts rule), and note the time.
- On `PBT_APMRESUMEAUTOMATIC` (and `PBT_APMRESUMESUSPEND`): wait a 10-second grace period, reset every running start timeout to its full length, then re-check ports, the proxy and process handles before showing any new state. A process is only Crashed when it has exited, never because a port did not answer right after resume.
- Measure timeouts with elapsed-time counters that are paused across sleep, not by comparing wall-clock times.
- Logs tab Hint: when an app logs `MySQL server has gone away`, `Lost connection to MySQL server`, `PROTOCOL_CONNECTION_LOST` or `ECONNRESET` to 127.0.0.1:\<MySQL port> within a few minutes after resume: "The app's database connection was closed while the PC slept (MySQL closes idle connections after wait\_timeout). It reconnects on the next try, or restart the app."
- HMR WebSockets from the browser drop and reconnect by themselves; nothing to do.
- Milestone test: sleep the machine for 10 minutes with a project Starting, one Running and MySQL running; after resume nothing shows Crashed and the Starting project still gets its full timeout.

## Ports

Every port is checked at the moment of start, not only when it was assigned.

- **Bind on loopback only.** Every service listens on `127.0.0.1`, never `0.0.0.0`. This avoids Windows Firewall prompts and exposure on the network.
- **Check by binding.** A port is free only if `TcpListener::bind(("127.0.0.1", port))` succeeds. This also catches ranges reserved by Hyper-V, WSL or Docker (`netsh int ipv4 show excludedportrange protocol=tcp`), which can change after a reboot.
- **Never reuse across projects.** The allocator reserves every port saved in any project, running or not, before picking a new one.
- **Fail with a fix.** A busy port at start reports the port, the service name and, when visible, the owning process, plus a "Reassign port" action that picks a new free one and saves it.
- **Internal ports stay internal.** FastCGI ports (from 9100) and MySQL X Protocol are not exposed to users; X Protocol is turned off (`mysqlx = OFF`).
- **Default ranges:** Web proxy 80 (the user can change it), project web servers 8080+, Node apps 3000+, php-cgi 9100+, MySQL 3307+, PostgreSQL 5433+, MongoDB 27018+ (so a MongoDB already on 27017 is left alone), Redis 6380+, Meilisearch 7701+ (so a Meilisearch already on 7700 is left alone), Mailpit SMTP 1025+, Mailpit UI 8025+.

## Service-specific rules

| Service | Rule | Why |
| --- | --- | --- |
| php-cgi | Set `PHP_FCGI_CHILDREN=4` (or more) and `PHP_FCGI_MAX_REQUESTS=0` | Without children one slow request blocks the project; without `MAX_REQUESTS=0` php-cgi exits after a fixed number of requests |
| php-cgi | Start with `-c etc/<id>/php.ini`, `PHPRC` set, and the PHP directory first in `PATH` | Loads the right ini and the right `libcrypto`/`libssl` DLLs, so `curl` and `openssl` do not break |
| php-cgi | Enable only extensions whose DLL exists; set `curl.cainfo` and `openssl.cafile` to the bundled `cacert.pem` | A missing DLL stops startup; no CA bundle breaks HTTPS calls |
| php-cgi | Verify the worker count in tests (process count in the job) | Confirms `PHP_FCGI_CHILDREN` actually took effect on the PHP build in use |
| MySQL | First start runs `--initialize-insecure`; datadir per major.minor (`mysql-8.4`) | A patch upgrade keeps data; a series change starts clean instead of corrupting |
| MySQL | `bind-address=127.0.0.1`, `mysqlx=OFF`, `performance_schema=OFF`, small `innodb_buffer_pool_size` | Several instances can run side by side without port clashes or 400 MB each |
| MySQL | Always stop with `mysqladmin shutdown`; never auto-restart | Avoids InnoDB crash recovery on every start and hides no real failure |
| Apache | Own `PidFile`, logs and `ServerRoot` passed per project; load only modules that exist | Many instances share one install safely |
| Nginx | Per-project `pid` and all `*_temp_path` under `etc/<id>/`; create `logs/` and `temp/` in the prefix | Instances sharing one install do not collide; nginx on Windows fails without those folders |
| Node / Bun | Command runs from the project root with `PORT` set and `{port}` substituted | Dev servers bind the assigned port, not their default |
| All | Rotate or truncate logs over about 50 MB at start | Access logs grow without bound on long runs |

**If `PHP_FCGI_CHILDREN` has no effect on Windows.** The milestone test above decides. If the PHP build in use runs only one worker, PenDevo starts N separate `php-cgi` processes (N = the project's PHP workers, default 4) on N consecutive ports from the project's FastCGI port, all in the project's job. Nginx lists them in an `upstream` block (`server 127.0.0.1:9101;` … with `keepalive` off); Apache uses `mod_proxy_balancer` with one `BalancerMember "fcgi://127.0.0.1:9101"` per worker. Port reservation, the Runtime tab and the process chips then show the range (`php-cgi 8.4 :9101–9104`). Each worker restarts on its own when it crashes.

## Rust coding rules

Let the compiler reject whole classes of bugs, and make every remaining failure visible.

**Types**

- Newtypes for identifiers and ports: `ProjectId(String)`, `ServiceName` enum, `Port(u16)`. A port can never be passed where a PID is expected.
- State is an `enum` with data (`Crashed { exit_code, log_tail }`), never a set of booleans that can contradict each other.
- Match exhaustively; no `_ =>` arm on state enums, so a new state forces every handler to be updated.
- Shared state is `Arc<Mutex<...>>` per service; a type that is not `Send` (raw `HANDLE`) is wrapped once in `platform` with a documented `unsafe impl Send`.

**Errors**

- `thiserror` for typed errors inside the core (`PortBusy { port, service }`, `ComponentMissing { kind, version }`), `anyhow` only at the edges with `.context(...)` on every fallible call.
- No `unwrap()` or `expect()` outside tests. Enforce with Clippy: `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
- Every error shown to the user names the file, port or service involved and the next action.

**Unsafe**

- All `unsafe` lives in `platform::windows`, each block with a `// SAFETY:` comment. Handles are owned by RAII wrappers that close them in `Drop`, so no handle leaks on any error path.

**Logging**

- `tracing` with a file appender: one app log plus one log per service. Every state change is logged with project, service, PID and reason.
- In-memory log views keep a bounded ring buffer (5,000 lines per source), never the whole log.

**Hygiene**

- Pin exact versions of key crates (`=` in `Cargo.toml`) and commit `Cargo.lock`; upgrade deliberately, one crate at a time.
- CI only builds the release (see CI and release). `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` run on the Windows dev machine after every change and before every push.

**Readability**

- Code must be easy for a person to read. Prefer named variables and plain `for` loops over long iterator chains and clever shorthand.
- Give public functions explicit parameter and return types; keep functions short enough to read on one screen.
- Comment the why, not the what, especially around Win32 calls and every state transition.

## UI rules (egui)

The egui UI sends commands and draws the latest snapshot from the core; it never infers state and never blocks.

1. **`update()` never blocks.** No network calls, process waits, file scans or locks held across a frame. All work runs on the core's worker threads.
2. **Commands go through a channel.** The UI sends `Command` values (`StartProject`, `StopService`, `RestartService`, `Install`, ...) over a `std::sync::mpsc` channel to the core's command thread and returns immediately.
3. **State comes as one snapshot.** The core publishes an immutable `Snapshot` (projects, services, downloads, pending commands) as `Arc<Snapshot>` behind a `RwLock`. Each frame the UI clones the `Arc` once and draws only from it. No deltas, no UI-side copies of status.
4. **Repaint on change.** The core keeps a clone of `egui::Context` and calls `request_repaint()` after every state change. The UI repaints continuously only while a spinner or progress bar is visible.
5. **Commands are idempotent; the core is the guard.** Starting a running service is a no-op. Buttons are disabled while the snapshot shows a pending command for that service, but the core still rejects illegal transitions on its own.
6. **Logs are bounded.** Each source has a ring buffer of 5,000 cleaned lines in the core, filled by its tail thread (see Log pipeline). The log view reads a snapshot of the buffers it shows; it never reads files on the UI thread.
7. **Progress is visible.** Downloads show a `ProgressBar` with bytes done and total; MySQL first-time init and graceful stops show a `Spinner` with a short label.
8. **Screens are an enum.** `Page::{Projects, Project(ProjectId, ProjectTab), Databases, Services, Components, TerminalPath, Settings}`, selected from the left side panel (the project page opens from a project, on the tab asked for). New project, On start commands, Delete project, Install component, Add instance, Create database, Create user, Edit access, Reset password and Service log are `egui::Modal` dialogs; the project ··· menu is an egui popup. No other navigation framework.
9. **Closing the window stops services first.** On close request, show a small "Stopping services" view, stop every project gracefully (MySQL included, at most about 25 s), then exit.
10. **Icons come from an icon font.** egui has no icon set. Embed `egui-phosphor` (MIT) and use its glyphs as text, in the same `FontFamily` chain as Noto Sans. Pick the closest Phosphor glyph for each icon in the designs; no SVG or image loaders for icons.
11. **The log view draws only visible rows.** Do not put the log into a `TextEdit`: with All and six sources it would re-lay out 30,000 lines on every new line. Use `ScrollArea::vertical().stick_to_bottom(true).show_rows(ui, row_height, line_count, ...)` and draw only the rows in view. Each line's `LayoutJob` (ANSI colours, the coloured source prefix in All) is built once when the line arrives and cached as a `Galley`; lines are never wrapped, the panel scrolls sideways for long ones. Selection is by line: click a line, Shift+click or drag to extend, Ctrl+C copies the selected lines as plain text (without ANSI codes), Ctrl+A selects every line in memory. Turning Follow off keeps the scroll position while new lines arrive.
12. **Cards in one row share a height.** For rows of cards that should line up (the Database and Mail boxes in New project), a small helper remembers each row's tallest card from the previous frame in `ui.data_mut` and gives every card that minimum height. One frame of mismatch on first show is acceptable.
13. **Font weight maps to two faces.** Only Noto Sans Regular and SemiBold are embedded: weights 400 and 500 in the designs use Regular, 600 and 700 use SemiBold (`FontFamily::Name("bold")`). egui never fakes bold.
14. **Window size.** The window opens at 1100 × 640 logical points, which is also its minimum: `ViewportBuilder::with_inner_size([1100.0, 640.0]).with_min_inner_size([1100.0, 640.0])`; it can be resized and maximised. With the Windows title bar (about 31 points) the minimum is about 1100 × 671, so it fits the common 1920 × 1080 laptop at 150% scaling (work area 1280 × 672) and 1366 × 768 at 100% (work area 1366 × 720). Every design is drawn at the minimum size, plus one maximised example (1.1f, 1600 × 900). Size, position and maximised state are saved on exit and restored on launch; if the saved position is off every connected monitor, open centred on the primary monitor. If the work area is smaller than the minimum (for example 1920 × 1080 at 175%), open at the work area's size and rely on the scroll areas.

    **Growing with the window.** The sidebar stays 200 points wide; only the content area grows. Projects: when the content area is at least 1400 points wide, the list adds the Port and On start columns, and the rest of the extra width goes to the name and domain; process chips in an opened row wrap to the row's width. Tables (Databases, Components) give extra width to name, domain and path columns; number columns keep their width. The log viewer (project Logs tab, Service log dialog) takes all extra space. Settings and the project page's settings tabs: forms keep a maximum width of about 1000 points, left-aligned. Dialogs keep their size and stay centred. Content taller than the window scrolls inside its own area (`ScrollArea`): the project list, the main area of Databases, Components and Settings (the Services page itself stays fixed), the content of a project page tab, and the body of a dialog. A dialog is at most 600 points tall, or the window height minus 40 if that is smaller, with its header and footer always visible. Long names and paths are cut with an ellipsis (`Label::truncate`), never wrapped mid-word.

    **Crisp lines at any scaling.** At 125% or 150% a 1-point stroke falls between physical pixels and looks soft. Keep egui's pixel rounding on, draw borders and hatching with strokes of exactly 1 or 1.5 points, and round rectangle edges to physical pixels with `ui.painter().round_rect_to_pixels` (or the pinned egui's equivalent) before painting custom shapes.
15. **Layout that follows the window.** The sidebar is `SidePanel::left("nav").exact_width(200.0).resizable(false)`. Each frame reads `ui.available_width()`; for the project list, a content width of 1400 points or more turns on the Port and On start columns. Process chips in an opened row use `ui.horizontal_wrapped`. Forms call `ui.set_max_width(1000.0)`. No other breakpoints.
16. **Project rows are custom, not `TableBuilder`.** `egui_extras::TableBuilder` cannot span a row across all columns, and an opened row needs a full-width detail area. Keep one `ListColumns` struct with the column widths for the current width (name and domain take the remaining space; Port and On start only when wide); the header row and every project row lay out their cells with those widths so the columns line up, and an opened row draws its detail below itself at full width, indented to the name column. Draw all rows inside one vertical `ScrollArea` under a fixed header; a few hundred projects need no virtual scrolling. The active-filter chip row uses `ui.horizontal_wrapped` and is clipped to two lines; count the chips that fit and replace the rest with "+N more".
17. **Window size and position are remembered in the data folder.** Use eframe's window persistence (`NativeOptions::persist_window = true`) so size, position and maximised state come back on the next launch, and egui-winit's clamping keeps a window saved on a monitor that is gone inside the visible monitors. Point eframe's storage at `<data>\` with `NativeOptions::persistence_path` so nothing lands in `%APPDATA%`. If the pinned eframe has no `persistence_path`, turn eframe persistence off and save the outer rect and maximised flag in `settings.json` on exit, clamping them to the current monitors on launch.
18. **Popups and dropdowns.** The ··· menus, `ComboBox` lists and context menus are egui popups on the foreground layer (`Area` with `Order::Foreground`), not children of the scroll area they open from, so they are never clipped by it and never make it scroll. They open below their button and flip above when there is not enough room below (use the pinned egui's `Popup` API with an above/below fallback; `ComboBox` does this itself); if neither side has room, egui keeps them inside the window. A dropdown list taller than about 300 points gets its own scroll area inside the popup. Close any open popup when the area it was opened from scrolls (otherwise it drifts with its button, even out of view), on Esc, and on a click outside. Only one popup is open at a time.
19. **Keyboard shortcuts.** Ctrl+N opens New project, Ctrl+F focuses the project search, Ctrl+L opens the Logs tab of the project page that is open, Esc closes a popup or dialog or goes back from a project page, Ctrl+S saves the open settings tab. Read them with `ctx.input_mut(|i| i.consume_shortcut(...))` once per frame, never while a text field has focus (except Esc and Ctrl+S).

**Visual style: pen UI "Sketchbook minimal"**

PenDevo uses the Sketchbook minimal skin of PenCodio's pen UI: ivory paper, graphite greys, and colour pencil only on the main action, the current state and status. The MVP takes only the easy part of the style: fonts, colours and hatching in empty areas. Borders stay straight; wobbly pencil strokes and other skins come later. All values live in one `Theme` struct in `crates/app/src/ui/theme.rs` (no colour literals anywhere else), applied once through `egui::Visuals` and `egui::Style`, so another skin later is one more `Theme` value.

| Token | Value | Used for |
| --- | --- | --- |
| paper | `#FCFBF8` | app background (`panel_fill`) |
| surface | `#FFFFFF` | cards, dialogs, inputs (`window_fill`, `extreme_bg_color`) |
| sidebar | `#F7F6F1` | left navigation panel, 1 px `#E7E6E0` right border |
| subtle | `#F5F4EF` | inner panels, info boxes, process rows |
| chip | `#EFEEE8` | chips, dividers inside cards, hover fill |
| line | `#E7E6E0` | card and table borders (1 px) |
| control | `#B5B5AF` | button and input borders (1.5 px) |
| ink | `#2B2B28` | main text |
| ink-2 | `#4E4E4A` | secondary text, nav items |
| muted | `#6B6B66` | hints, labels, table headers |
| disabled | `#A3A39D` | disabled text |
| hatch | `#D9D8D1` | hatching lines |
| primary | `#2E54B8` | primary button (white text), links, selection, focus, selected template border, active segment |
| primary-dark | `#1E3A7B` | hover and pressed primary, active nav text |
| primary-tint | `#E8EEFB` | active nav item, selected card background |
| ok | `#267A4A` on `#E6F1EA` | running |
| warn | `#E3AE34`, box `#FBF1D9` | restart counters, hints |
| error | `#C2372B` dot, `#A3301F` text, `#FBEAE7` box, `#E9C4BE` card border | crashed, danger |
| overlay | `rgba(43,43,40,0.32)` | behind modals |
| log panel | `#2B2B28` background, `#E7E6E0` text, ANSI colours | log viewer |

- **Fonts.** Noto Sans for all UI text: screen titles 24 px SemiBold, dialog titles and the app name 20 SemiBold, section titles 17 SemiBold, project, service and instance names 14–16 SemiBold, sidebar items 14, buttons 13 (small buttons 12), body text 13–14, small text and table headers 11–12 (SemiBold 600 for labels). Noto Sans Mono for paths, ports, commands and logs.
- **One primary button per screen or dialog**, filled `primary` with white text. Other buttons are white with a 1.5 px `control` border. Danger is red text only (Delete in a menu) until the confirmation dialog, where the button is filled red.
- **Shapes.** Corner radius 7 for controls, 10 for cards, 12 for dialogs. Control height 32 px (small buttons 24–26 px).
- **Status** is always a dot plus a word (Running, Crashed, Stopped), never colour alone.
- **Hatching** only in empty states (no projects yet, no logs yet, no databases yet), behind the empty-state message. Draw 1 px `hatch` lines at 45°, 7 px apart, with `Painter::line_segment` clipped to the area. No hatching in the sidebar, on controls, tables or text.
- **egui mapping.** `Visuals::light()` as the base; set `panel_fill`, `window_fill`, `extreme_bg_color`, `faint_bg_color`, `hyperlink_color`, `selection.bg_fill`, and each `widgets.{inactive, hovered, active, open}` `bg_fill`, `weak_bg_fill`, `bg_stroke`, `fg_stroke`, `corner_radius` from the table. Set `text_styles`: Heading = 24 SemiBold, Button = 13 proportional, Body = 14 proportional (Noto Sans), Small = 12, Monospace = 13. Small helpers in `ui/pen.rs` for what `Visuals` cannot express: `primary_button`, `danger_text_button`, `chip`, `status_dot`, `hatch(rect)`, `section_title`.
- **Snapshot tests** (`egui_kittest`) cover the Projects screen, New project and one dialog, so a theme change that breaks the look is caught.

## Testing strategy

Most lifecycle bugs can be reproduced with a fake service, so they are tested on every commit, not found by users.

**Fake service binary** (`fakesvc`, part of the workspace). Its flags make it: listen on a port, sleep, exit with a code after N ms, crash on start, spawn N grandchildren, ignore termination for N ms, or print to stdout/stderr in a loop.

| Layer | What it covers | Where it runs |
| --- | --- | --- |
| Unit: state machine | Every legal and illegal transition, generation counter, `stopping` flag, retry budget | Any OS, every commit |
| Unit: config generation | Snapshot tests of `httpd.conf`, `nginx.conf`, `php.ini`, `my.ini` per project (`insta`) | Any OS, every commit |
| Integration with `fakesvc` | Double-click start, stop during start, crash loop stops after 3, port still held after kill, grandchildren killed on stop, app process killed leaves no child | Windows dev machine, before every push |
| Integration with real services | php-cgi + Apache and + Nginx serving a page, MySQL init/stop/start keeps data, two PHP versions side by side | Windows dev machine, before each release |
| Soak / chaos | 10 projects running for hours; a script kills random services and checks that status and recovery are correct | Windows, before each release |
| UI | Each egui screen rendered with \`egui\_kittest\` from scripted snapshots (crash, restart, flapping, download in progress) | Any OS |

Rule for every bug found: first add a test that reproduces it (usually with `fakesvc`), then fix it.

## Release checklist

- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings` and all tests pass on the Windows dev machine (CI does not run them unless asked)
- [ ] Release built by the Build workflow from a tagged commit, not on a dev machine
- [ ] `panic = "abort"` present in the release profile
- [ ] Soak test: 10 projects for at least 2 hours with random kills, no orphan processes, no handle growth in Task Manager
- [ ] Kill the app from Task Manager while 3 projects run: every service process is gone within a few seconds
- [ ] Reboot with projects running: MySQL shut down cleanly (no recovery messages in `mysql-error.log` on next start)
- [ ] Catalog URLs checked (Apache, Nginx, MySQL fixed versions still download) and SHA-256 verified where the source publishes it
- [ ] Binary is not obfuscated or packed; version info (company, product, version) filled in
- [ ] Not code-signed in the MVP: SHA-256 of each release file published in the release notes, and the README's "Unknown publisher / SmartScreen" section is up to date
- [ ] Scanned on VirusTotal; any false positive reported to the vendor before announcing
- [ ] Server-side resolution of `*.localhost` checked on Windows 10 and Windows 11: Node `fetch`, `http.get` and axios with the preload on and off; Bun preload; PHP curl and `file_get_contents` with the bundled PHP builds; `curl.exe`. The results are written in the README, and the Hint and Copy internal URL cover every case that still fails.
- [ ] `PHP_FCGI_CHILDREN` checked on the bundled PHP builds; if it has no effect, the multi-process fallback is in place and tested with 4 parallel requests.

* [ ] Release built with static C runtime: `pendevo.exe` starts on a clean Windows 10 VM with no Visual C++ Redistributable
* [ ] App opens on a clean machine and in a VM (it draws with OpenGL through `glow`)
* [ ] Vietnamese text renders and types correctly (Unikey, EVKey) in every input; `OFL.txt` ships with the release
* [ ] The minimum 1100 × 640 window fits a 1920 × 1080 screen at 150% and a 1366 × 768 screen at 100% with the taskbar visible; maximised on a 1920 × 1080 screen at 100%, Projects shows 2 columns and nothing stretches awkwardly; size and position are restored after restart
