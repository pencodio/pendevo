# PenDevo feature list (roadmap step 23.0)

This file drives the user guide (milestone 23). It is kept in the repository and is not linked
from the guide's pages. Step 23.8 fails while any line of it has no place in the guide.

It has three parts: **Features**, **Rules** and **Words**.

## How it was made

Sources, read in full: `docs/pendevo-mvp-spec.md`, every section (A to BV) of
`docs/design-updates.md`, every step line of `docs/plan.md` and `docs/roadmap.md`,
`docs/manual-test.md`, `docs/releasing.md`, `docs/update-contract.md`, the README, and the
code: `crates/core/src/api/commands.rs` (every `Command`), `crates/core/src/settings.rs` (every
Settings field), the help text of `pendevo` (`crates/cli/src/help/`: every subcommand and
option), the template code (`crates/core/src/templates/`), the engine (`crates/core/src/engine/`)
and every user-facing message string of `crates/core`, `crates/cli` and `crates/app`.
Left out as dropped or not real: the MCP server (milestone 33), RabbitMQ (19), Caddy and
FrankenPHP (20), minisign and manifest signing (27, 34.12), the backup before Remove instance
(42.6a), the "Start while running in a terminal" dialog
(7.7c3, never built), HTTP/2 and a global HTTP-to-HTTPS switch (12), `pg_upgrade` (13), Start
with Windows (16). Milestone 42.13 is deferred and has no line here.

Where a document and the code disagree, the code was used and the point is listed under
**Document and code disagree** at the end of this file.

**Second pass (the other way round).** After the lists were written, a script took every
`Command` variant, every Settings field (nested ones too: `defaults.*`, `proxy.*`, `ports.*`,
`php.*`), every help topic of `pendevo help --json` and every option of those topics, and
searched this file for each name. Each name that was missing was added; the list is in
**Second pass: what it caught** at the end of this file.

Guide pages and their anchors (steps 23.2 to 23.7; the names are fixed):
`getting-started.md`, `projects.md`, `databases.md`, `components-services-settings.md`,
`command.md`, `adding-by-hand.md`, `troubleshooting.md`. A reference such as
`projects.md#project-check` means that section of that page.

Source tags: `SPEC` spec, `DU §X` design-updates section, `R n.n` roadmap step, `P n.n` plan
step, `MT` manual-test, `README`, or a code path under `crates/`.

---

# Part 1: Features

## 1.1 Projects: list and rows

- Projects page: title line with counts ("10 projects · 4 running · 1 crashed · 5 stopped"), search, one primary **+ New project** [SPEC 1.1] → projects.md#project-list
- Search by name and domain, case-insensitive [SPEC l.36] → projects.md#project-list
- Status tabs All / Running / Crashed / Stopped with live counts (Starting and Stopping count as Running; Not set up counts as Stopped) [SPEC l.35] → projects.md#project-list
- Filter popup: Runtime (PHP, each PHP version, Node.js, Bun), Web server, Template; OR inside a group, AND across groups; badge, chip row, "N of M shown", Clear all [SPEC l.36-37, design 1.1c-e] → projects.md#project-list
- Sort by Name, Status (crashed first), Last started [SPEC l.38; settings.rs `ProjectSort`] → projects.md#project-list
- Status tab, filters and sort are remembered for the next start (`projects_view`) [settings.rs] → projects.md#project-list
- Row: status dot, name, domain, runtime chip, server chip, status word, actions, **···** menu; double-click the empty part opens the project page [SPEC 1.1] → projects.md#project-list
- Row actions by state: Running Open · Stop · terminal · Share; Starting Open · Stop · terminal · Share (disabled); Crashed View log · Restart; Stopped Start; Not set up Open terminal [SPEC 1.1, DU §BL.14, §AG.4] → projects.md#project-list
- Terminal icon on every row and the project page header in every status [DU §AG.4, R 36.19] → projects.md#terminal-and-activate
- Red Stop, blue-outline Start [DU §AH] → projects.md#project-list
- Detail area under a row (process chips with Restart and View log, error line, Xdebug state, suggestion bar, warnings); rows open by themselves when Crashed, Starting, Not set up, Running in terminal or with a warning; at app start only for projects that start with PenDevo [SPEC l.34, DU §AC] → projects.md#project-list
- "Start when PenDevo opens" checkbox in the open row [DU §O; `Command::SetProjectStartOnOpen`] → projects.md#project-list
- Wide window (≥ 1400 pt): Port and On start columns [SPEC 1.1f] → projects.md#project-list
- Services strip on Projects: a chip per instance, Web proxy, Mailpit, Manage link [SPEC 1.1; DU §U, §X, §BZ] → projects.md#project-list
- Footer line with the latest notable event; first-run footer shows the data and projects folders [SPEC 1.1h] → getting-started.md#first-start
- Status words: Not set up, Starting, Running, Stopping, Stopped, Crashed, Running in terminal, "PHP 8.4.15 missing" [SPEC, DU §Z] → projects.md#project-list
- **New** tag on projects found in a parked folder until opened, started or changed [R 39.1] → projects.md#parked-folders
- "This project needs a look" mark on a row (amber triangle, tooltip with the first problem) [DU §BA.7] → projects.md#project-check
- Loading state at start: locked sidebar, "Loading…" subtitle, placeholder rows, stage text [DU §W, R 26.3] → getting-started.md#first-start
- "Install the basics" box on first run (PHP, Node.js, MySQL; nothing ticked; **Choose versions…**, **Install N components**; Retry on a failed row) [SPEC 1.1h, DU §U] → getting-started.md#install-the-basics
- "Install the Web proxy" dialog 0.1 when no Nginx build exists (no ✕, Esc does nothing, **Quit PenDevo** asks first, proxy starts when the install ends) [DU §U, R 25] → getting-started.md#first-start
- Empty-match state "No projects match" with **Clear filters** [SPEC l.37] → projects.md#project-list
- Over-six-months notice (clock icon, **Check for updates**, **Hide for 30 days**, ×) [DU §AY] → getting-started.md#updates

## 1.2 Projects: the ··· menu

- Open folder, Open in editor, Open terminal here, Copy activate command, Copy URL, Copy internal URL, Open by port, View logs, On start commands…, Reinstall dependencies, Project settings…, Reassign ports, Duplicate with another version…, Share on the internet…, Stop sharing, Delete project… [SPEC l.50, DU §A, §O; `Command::Open`, `WriteActivateScripts`] → projects.md#project-menu
- Copy URL / Copy internal URL / Open by port (`http://127.0.0.1:<port>`) [SPEC l.50] → projects.md#calls-between-projects
- Reassign ports: only busy ports get new ones; the project must be stopped; toast "Every port of {name} is free. Nothing changed." [`Command::ReassignPorts`, engine/project_edits.rs] → projects.md#project-menu
- Reinstall dependencies: clean install at the next start (stopped) or now [`Command::ReinstallDependencies`] → projects.md#on-start-commands
- Duplicate with another version: new project on the same code folder, name `<name>-<version>`, own ports, On start commands off by default with reasons [DU §A; `Command::DuplicateProject`] → projects.md#duplicate
- Delete project (see 1.10) → projects.md#delete

## 1.3 Projects: creation (New project)

- New project dialog: template grid, Name, Folder + Browse, Domain (suffix fixed beside it), Aliases, runtime and builds, Web server, Backend or App port (Auto), On start summary + Edit, Start with, template note [SPEC 1.4, DU §V; `Command::CreateProject`] → projects.md#new-project
- Create and open terminal: checkbox "Open a terminal in the folder after creating" (on, remembered); button reads **Create and open terminal** or **Create project** [DU §AG.3] → projects.md#new-project
- A missing build shows "(download)"; Create downloads it first inside the task, with progress and Cancel [SPEC l.22, R 7.7c1] → projects.md#new-project
- Version lists: installed builds first, then downloadable; archived releases hidden unless installed; defaults from Settings › New projects [DU §T, §AB.5] → projects.md#versions-and-builds
- Cancelled create deletes what it made (the folder only when this create made it) [DU §U, P 6] → projects.md#new-project
- Create is a tracked task; ports and domain are checked at once; projects being created count as taken [R 7.7c1] → projects.md#rules-when-you-create-a-project
- Domain field takes only the name; the suffix is fixed text beside it; aliases typed without the suffix get it [DU §I.2, §BM, §BO] → projects.md#domains-and-aliases
- Existing folder follows the folder: typed folder names the project; runtime follows the folder (bun.lock → Bun, package.json without PHP → Node.js, else PHP) until you pick; **Create** greyed with red reasons [DU §BT.1] → projects.md#existing-folder
- Node.js version for PHP projects (for `npm run build`; default None; required for Laravel; Existing folder with package.json suggests the Settings default) [DU §AG.1, R 29.3] → projects.md#node-for-php
- Template needs Node.js minimums; older builds left out of the list, with a note "{who} needs Node.js {}; older builds are not offered." [DU §AA.3, R 36.2; assets/templates.json] → projects.md#rules-when-you-create-a-project
- After the scaffolder runs, `engines.node` of the new package.json is checked against the chosen Node.js; the create stops and removes its files if it does not fit [R 36.2; core/templates/requirements.rs] → projects.md#rules-when-you-create-a-project
- Start with chips and multi-select of database instances; Joomla, WordPress and Laravel prefill the first MySQL, else MariaDB instance [DU §AE.1-2; templates/choices.rs] → projects.md#start-with
- New project note under On start: "Mail from PHP goes to Mailpit (:1025). Create databases in Databases." [DU §AE.1] → projects.md#new-project

## 1.4 Templates (what each does by itself)

- **Blank** (PHP, Node.js or Bun): creates an empty folder (must be missing or empty); PHP writes no `index.php`; Node.js and Bun are saved Not set up until a start command exists; offers a terminal with the runtime on PATH [DU §AG.3] → projects.md#templates
- **Existing folder**: reads composer.json, package.json, lockfiles, top-level `.php`, static HTML; changes nothing in the folder; On start commands come from the files [P 6, R 22.8, 42.8] → projects.md#existing-folder
- **Laravel**: `composer create-project laravel/laravel` (no version choice; Composer 2 and Node.js required), then `npm install` and `npm run build` once; no `vite` process; hot reload is your own `npm run dev` in the project terminal [R 29, DU §AG.2] → projects.md#laravel
- **WordPress**: latest from api.wordpress.org, SHA-1 checked, unwrapped; `WP_HOME` and `WP_SITEURL` added to wp-config-sample.php from the opened host [P 6, DU §M.6] → projects.md#wordpress
- **Joomla**: latest GitHub release, SHA-256 checked; no database made (use Databases) [P 6] → projects.md#joomla
- **Next.js**: `create-next-app`; start `npm run dev -- -p {port} -H 127.0.0.1` (Bun: `bun run dev -p {port} -H 127.0.0.1`); an old default command is rewritten when the project opens [DU §BF.2] → projects.md#node-frameworks
- **Nuxt**: `nuxi init`; start `npx nuxi dev --port {port}` plus `--host 127.0.0.1` [P 6] → projects.md#node-frameworks
- **Vite** (React or Vue): `create-vite`; start `npm run dev -- --port {port} --strictPort --host 127.0.0.1` [P 6] → projects.md#node-frameworks
- Bun variants use `bunx`, `bun create`, `--use-bun` [R 29] → projects.md#node-frameworks
- Scaffolders run in the project runner environment, non-interactive flags, log `create.log`, 20 minute limit, cancel [P 6] → projects.md#node-frameworks
- Template defaults: On start commands, web root (`public` for Laravel), install steps by lockfile [SPEC l.84-94, P 6] → projects.md#on-start-commands
- Old Laravel or old JS framework versions are made in a Blank terminal (milestone 29 note) [R 29] → projects.md#templates
- Other frameworks (Astro, SvelteKit, Remix, Symfony…): scaffold with the tool, then Existing folder or `pendevo create` [help text] → projects.md#existing-folder

## 1.5 Parked folders

- Parked folder: every direct subfolder is a project named after the folder, registered as `pendevo create` in it would (nothing started, no database, no download) [R 39.1] → projects.md#parked-folders
- The projects folder is parked by default (`park_projects_folder`); more folders in Settings › General › Parked folders or `pendevo park` [settings.rs, R 39.4] → projects.md#parked-folders
- Skipped: names starting with `.` or `_`, hidden and system folders, folders of existing projects; empty, cloning (`.git\index.lock`) and nothing-runnable folders wait and are watched [R 39.1, engine/parked.rs] → projects.md#parked-folders
- Taken name or domain gets a number (`api-2`, `api-3`) with the reason in the New tag's tooltip [R 39] → projects.md#parked-folders
- A renamed folder is a new project; a deleted unchanged project is removed with its folder; a changed one stays with "folder is gone" [R 39.1] → projects.md#parked-folders
- Delete in a parked folder moves the code folder to the Recycle Bin; restoring it brings the project back [R 39.6] → projects.md#delete
- A package.json without dev or start script registers as Not set up; static-only folders as Blank PHP [R 39.2] → projects.md#parked-folders
- Folder watch is on the project folder only, never the web root [R 39.7] → projects.md#parked-folders

## 1.6 Project page and settings

- Project page: back button, name, status line (state, domain link, framework, folder), actions; opens on Logs when crashed or starting, else General [SPEC l.52] → projects.md#project-page
- Tabs: Logs, General, Runtime, PHP (PHP projects), Node (Node.js/Bun projects), Environment, Proxy, Behaviour; hints on tabs ("3 changed", red "exit 1") [SPEC l.54-62] → projects.md#project-page
- One **Save and restart** footer (count, what restarts, Cancel); a running project restarts only what changed (php.ini change restarts php-cgi only) [SPEC l.64, P 7.8j] → projects.md#project-page
- "Changed elsewhere" band with **Keep my edits** and **Load the new values**; stale saves are refused [DU §AU, R 42.4] → projects.md#project-page
- General tab: name, folder, web root, domain, aliases [SPEC l.56] → projects.md#project-page
- Runtime tab: PHP version, Apache or Nginx and version, Node.js or Bun, ports, PHP workers (default 4); "changed" chip + Undo [SPEC l.57] → projects.md#runtime-tab
- PHP tab: memory_limit, upload_max_filesize, post_max_size, max_execution_time, max_input_vars, display_errors, date.timezone, each with project value, default, "changed" chip or "auto" [SPEC l.58] → projects.md#php-tab
- post_max_size never smaller than upload_max_filesize; web server upload limit and FastCGI timeout follow them ("Kept in step for you") [SPEC l.64] → projects.md#php-tab
- `php.override.ini` per project, loaded last, never rewritten, **Open php.override.ini** [SPEC l.58] → projects.md#php-tab
- PHP Extensions card: a tick per `ext\php_<name>.dll`; OPcache and Xdebug not listed; only the difference from the usual list is stored; missing extension amber line with **Turn off** [DU §P] → projects.md#extensions
- PHP extensions from `composer.json` `ext-*` requirements are turned on by themselves when `pendevo create` reads a repository [R 22.9; templates/repo.rs] → projects.md#extensions
- PECL extensions redis, apcu, imagick, mongodb: **Install** adds to the PHP build, tick per project; Remove refused while a running project has it loaded, turned off elsewhere [DU §P, §AI.15; `Command::InstallPeclExtension`, `RemovePeclExtension`] → projects.md#extensions
- Xdebug per project (off by default): DLL downloaded once per PHP version (7.1 to 8.x), `xdebug.mode=debug`, port 9003, "Xdebug" chip, **Copy VS Code launch.json**, Cancel link while downloading [SPEC l.66, DU §K; `Command::SetXdebug`, `CancelXdebug`, `RemoveXdebug`] → projects.md#xdebug
- Node tab: start timeout (120 s), NODE_OPTIONS, "Resolve *.localhost to 127.0.0.1 inside this project" (on) [SPEC l.59] → projects.md#calls-between-projects
- Node tab Package manager (detected from lockfile), Dev command with `{port}` [SPEC 1.3c] → projects.md#on-start-commands
- Environment tab: key=value pairs for every process [SPEC l.60] → projects.md#project-page
- Proxy tab: proxy_read_timeout (300 s); URL rewriting (Auto / Send to index.php / Files only) on Nginx PHP projects; "Apache reads .htaccess" on Apache [DU §BB] → projects.md#url-rewriting
- Behaviour tab: run in PenDevo (logs) or in a Terminal window, **Keep the window open**, **After a crash: restart automatically**, **When PenDevo opens: start this project** [SPEC l.62, 1.3f] → projects.md#behaviour-tab
- Live reload row (PHP projects): switch, status line, watch script bar, cache-plugin hints, stale .min.css notice, defaults per template [BX, R 43]; "No live reload on these paths" field (WordPress `/wp-admin`, `/wp-login.php`; Joomla `/administrator`) [BX 12, R 44] → projects.md#live-reload-skip-paths
- Switch PHP version regenerates php.ini and warns if composer.json requires a PHP the new one does not satisfy [SPEC l.75] → projects.md#versions-and-builds
- Switch Apache and Nginx: same backend port, route unchanged; `.htaccess` warning when moving to Nginx; `apache.override.conf` / `nginx.override.conf` [SPEC l.76] → projects.md#change-versions
- Switch Node.js or Bun: major change or Node.js ↔ Bun marks "dependencies need reinstall"; warns against `.nvmrc`, `.node-version`, `engines.node` [SPEC l.77, l.108] → projects.md#change-versions
- A project pins a build id (folder), never a version; newer installs do not change it; missing build "PHP 8.4.15 missing" with **Install** [DU §B, §D, §Z; `Command::InstallMissingBuilds`] → projects.md#change-versions
- Project terminal and activate scripts: `activate.ps1` and `activate.cmd`, **Copy activate command**, toast after a runtime change [P 7.7c2; `Command::OpenTerminal`, `WriteActivateScripts`] → projects.md#terminal-and-activate
- Run in a Terminal window: own console window, "Bring window to front", **Show logs here instead**; auto-restart disabled [SPEC l.129-135; `Command::BringWindowToFront`] → projects.md#terminal-window
- Running in terminal: a listener on the app port started outside PenDevo shows "Running in terminal"; **Stop…** ends that process tree after confirm [SPEC l.125; `Command::StopTerminalProcess`] → projects.md#running-in-terminal
- Wrong-port warning: "Listening on :5173, not on its port :3005…" with **Fix start command** [SPEC l.128, R 37.2] → projects.md#project-check
- Suggested start command bar (**Use this**, **Edit**) for Not set up Node.js or Bun projects; framework table (Astro, Vite, SvelteKit, Remix, Next.js, Nuxt, Angular, NestJS, Hono, Elysia, Fastify, Koa, Express) [SPEC l.113-124; `Command::UseSuggestion`] → projects.md#on-start-commands
- On start commands dialog: install steps, `package.json` scripts as checkboxes, "+ Custom process", per-process auto-restart switch [SPEC 1.5] → projects.md#on-start-commands
- Dependency installs before start only when needed (composer: vendor missing or older than composer.lock; npm/pnpm/yarn/bun: node_modules marker or lockfile newer); npm 6 marker `.pendevo-npm-install`; no install when package.json has no dependencies [SPEC l.81, DU §AA.1] → projects.md#on-start-commands
- Start order inside a project: installs → php-cgi + web server → processes; stop in reverse [SPEC l.83] → projects.md#start-order
- Connection details per linked database on the project page: Host, Port, User, masked password, Copy URL, **Open in Databases** [DU §AE.3, §AI.9, §AO.10] → projects.md#start-with
- `public/hot` stale warning on Laravel with **Remove public/hot** [DU §AG.5; `Command::RemoveViteHot`] → projects.md#project-check
- Start waits for HTTP: Starting until the URL answers; no answer within the start timeout keeps Running with an amber warning, rechecked every 3 s [DU §AU.3-4, R 22.13; `Command::HttpAnswered`] → projects.md#start-order
- Process chips: restart one process of a running project [`Command::RestartProcess`] → projects.md#project-page
- Node.js dev servers on a custom suffix: allowed-hosts environment variable and proxy rules so Vite, Nuxt and Next.js accept the name [DU §I.3] → projects.md#domains-and-aliases
- Backends answer 403 to names that are not the project's (and to requests without the proxy key) [DU §BF.4, R 34.6] → projects.md#calls-between-projects

## 1.7 Project check

- "This project needs a look" band (first problem, "(+N more)", **Details**) and dialog; "Good to know" for notes only; reports, never fixes, never blocks [DU §BA, R 37] → projects.md#project-check
- Checks: folder gone or empty, looks like another kind of project, web root or index file missing, PHP or Node.js not fitting composer.json / engines.node / .nvmrc, config pointing at a missing port or database, `vendor` or `node_modules` missing, package.json or start script gone, other package manager's lockfile, the port a timed-out app listens on [R 37.1; project_check/] → projects.md#project-check
- Runs at open, on Start, when watched files change (package.json, composer.json, lockfiles, `.htaccess`, `.env`, `wp-config.php`, `configuration.php`, `.nvmrc`, `artisan`), on page open, on window focus, after a settings change, after an instance's database list is read [R 37.2; `Command::CheckProject`, `CheckProjectNow`, `WindowFocused`] → projects.md#project-check
- `problems` in `pendevo describe --json` and in a failed `pendevo start` [R 37.5] → command.md#describe

## 1.8 Calls between projects, domains and links

- Domain `<name>.<suffix>` per project plus aliases; `.localhost` names need no hosts file and no administrator [SPEC l.201] → projects.md#domains-and-aliases
- The `.localhost` twin of a custom-suffix name keeps answering [P 10] → projects.md#domains-and-aliases
- Domain shown as a link in the row and the page header (opens https://<domain> and starts the project) [DU §BL.10] → projects.md#start-on-first-visit
- Server-side `*.localhost` for Node.js: preload `pendevo-dns.cjs` through NODE_OPTIONS `--require`; Bun works without it; hint text when a name does not resolve [SPEC l.203-207, README] → projects.md#calls-between-projects
- Copy internal URL (`http://127.0.0.1:<port>`) for calls between projects [SPEC l.50] → projects.md#calls-between-projects
- Domain suffix change (Settings › Web and domains): confirmation dialog listing each rename; domains and aliases renamed, proxy reloaded, no project restart [DU §I, §Q; `Command::SaveSettings`] → components-services-settings.md#settings-web-and-domains
- WordPress address: `WP_HOME` and `WP_SITEURL` offered for older projects on suffix change, Domain field and `config --domain`; backup of wp-config.php first [DU §M.7; `Command::AddWordPressSiteAddress`] → projects.md#wordpress-address

## 1.9 Start on first visit and start order

- Opening the link of a stopped project starts it: the Web proxy serves a start page with each part's state and **Try again** [R 40.3, DU §BL; `Command::StartFromBrowser`] → projects.md#start-on-first-visit
- Start of a Stopped project and Restart of a Crashed one also open the browser (not for Start with PenDevo, restart after save, the CLI, terminal projects) [DU §BL.9, §BL.14] → projects.md#start-on-first-visit
- Start order when PenDevo opens: Web proxy and Mailpit first, then instances one at a time, then all projects together; waiting items show Starting [DU §BK, R 40.1] → projects.md#start-order
- Starting a project starts an installed Web proxy that is not running; failure is a toast and never fails the project [R 22.6, DU §AR] → projects.md#start-order
- Longer waits: proxy, Mailpit, php-cgi and web servers wait for their port up to 5 minutes while the process lives; Adminer 15 s; Node.js dev server keeps the Node tab timeout [R 40.1] → projects.md#start-order
- Start with: the project starts its linked instances first and waits; a failed instance makes the project Crashed ("… did not start: <reason> · the project was not started"); Stop never stops instances [DU §AE.4, R 30] → projects.md#start-with

## 1.10 Delete

- Delete in a parked folder: code folder to the Recycle Bin; Deleted and Kept boxes; no typed name; red **Move to Recycle Bin** [DU §BC.4] → projects.md#delete
- Recycle Bin refuses (network or removable drive, too large): amber box with the reason and **Delete permanently** (typed name) [DU §BC.5; `Command::DeleteProject`] → projects.md#delete
- Delete outside parked folders: **Remove from PenDevo**, code folder stays [DU §BC.6] → projects.md#delete
- Databases are never dropped by a project delete; linked ones are named [R 39.4] → projects.md#delete
- Delete removes settings, On start commands, proxy route, `etc\<name>`, `logs\<name>` [SPEC 1.6] → projects.md#delete

## 2. Databases and other instances

- Instances: named, own port and data folder, "Start when PenDevo opens"; several per engine side by side [SPEC l.144] → databases.md#instances
- Engines: MySQL (5.7.44 EOL, 8.0, 8.4), MariaDB, PostgreSQL 14 to 19, MongoDB, Redis, Meilisearch [DU §J, §N, §AI, §AO] → databases.md#engines
- Add instance dialog: engine, Name, Version, Port (Auto), **Start when PenDevo opens**, per-engine note [SPEC 2.2; `Command::AddInstance`] → databases.md#add-instance
- Instance actions: Start, Stop, Restart, remove [`StartInstance`, `StopInstance`, `RestartInstance`, `RemoveInstance`] → databases.md#instances
- Statuses: Initializing, Starting, Restarting, Restoring (Meilisearch restore), Running, Stopping, Stopped, Crashed [DU §X] → databases.md#instances
- Long starts: wait up to 20 minutes while the process lives; then stopped, not crashed; "Starting · 2:31"; Stop works at any time [DU §AZ, R 36.10] → databases.md#start-order-on-a-slow-disk
- Databases list: one line per instance, group headers per engine (fold state remembered in `databases_folded`), engine filter chips from 6 instances [DU §AP] → databases.md#instances
- Instance page: header info line, connection strip (address, Copy Address, Copy password on Redis, Adminer, HeidiSQL, Compass; on Meilisearch Copy URL, Copy .env, Copy key and Open dashboard) [DU §BD, §BZ] → databases.md#adminer-and-tools
- Databases table: name, size, users, last backup; Creating and Dropping rows; icon buttons for Backup, Drop, Delete user [DU §AL] → databases.md#create-and-drop
- Create database: name, charset (utf8mb4), collation (utf8mb4_unicode_ci), optional user with all privileges, generated password New/Copy [SPEC 2.3; `Command::CreateDatabase`] → databases.md#create-and-drop
- Drop database: typed name, red **Drop**, no backup is made (see Rules); refused while a project uses it [DU §BV; `Command::DropDatabase`] → databases.md#create-and-drop
- Users: Create user, Edit access (tick databases or "All databases, including new ones"), Reset password, Delete user; `root`, `postgres`, `pendevo_admin` rows [SPEC 2.1-2.6; `CreateUser`, `ChangeAccess`, `ResetPassword`, `DeleteUser`] → databases.md#users
- Root password set, change, and Recover root (restart once with a one-time init file) [`SetRootPassword`, `RecoverRoot`] → databases.md#users
- Passwords generated (20 letters and digits), stored encrypted with Windows DPAPI, masked in the UI, decrypted only on Copy [P 4, 7.5] → databases.md#users
- Copy ▾ on a database row: .env lines, URL, Database name, User, Password (`DB_HOST`, `DB_PORT`, `DB_USER`, `DB_PASSWORD`, `DB_NAME`, `DATABASE_URL`; `DB_CONNECTION=pgsql`; mongodb `DB_URI`; Meilisearch Copy URL and Copy .env with `SCOUT_DRIVER`) [SPEC, DU §N.7, §AI, §AO, §BZ] → databases.md#create-and-drop, databases.md#meilisearch
- Backups: `<data>\backups\<instance>\<db>-<yyyy-mm-dd-hhmm>-<reason>.sql.gz` (reasons: manual, before-import, before-restore; before-drop only on old files); Backups card with Restore, Show in folder, Delete; newest 10 + "Show all"; cancellable task [DU §AJ; `BackupDatabase`, `ReadBackups`, `DeleteBackup`] → databases.md#backups
- Import and Restore (instance page only): .sql, .sql.gz, .zip with one .sql, a PenDevo backup; MongoDB .archive.gz, .archive, zipped mongodump; options **Back up first**, **Drop all tables first**; progress and Cancel; collation mapping [SPEC 2.7, DU §AM, §BR.2; `ImportDatabase`] → databases.md#import-and-restore
- Safety layers for Restore and import with drop: free-disk check, file integrity check, backup read-back, trial load into `<name>__restore_check`, put-back on failure, keep last 5 safety backups [DU §AS, R 22.7a] → databases.md#import-and-restore
- Import runs as a chosen user of the database (never root, postgres, pendevo_admin or an all-databases user) [DU §BE, R 34.5] → databases.md#import-and-restore
- Warning box when a running project uses the instance during Import, Restore or Drop [DU §BS.1] → databases.md#import-and-restore
- Instance Config dialog: MySQL/MariaDB (innodb_buffer_pool_size, max_allowed_packet, max_connections, sql_mode), Redis (maxmemory, policy, persistence, password), PostgreSQL (shared_buffers, work_mem, max_connections, log_min_duration_statement), MongoDB (Authentication, cacheSizeGB, maxIncomingConnections, slowOpThresholdMs), Meilisearch (Master key, max_indexing_memory, max_indexing_threads); override file per instance; Build field within the same version line [DU §L, §N.6, §AI, §AO, §Z; `SetInstanceConfig`, `OpenInstanceOverride`] → databases.md#config
- Remove instance: typed name, names linked projects, deletes the data folder, keeps backups [DU §AE.5, §BR.1] → databases.md#instances
- Set instance Start when PenDevo opens; set a project's Start with [`SetInstanceStartOnOpen`, `SetProjectStartWith`] → databases.md#instances
- Adminer (MySQL, MariaDB, PostgreSQL): own build, started on first click on the newest PHP, route `adminer.<suffix>`, signs in only to PenDevo instances [SPEC l.155, DU §K.5, §BF.3; `OpenAdminer`] → databases.md#adminer-and-tools
- HeidiSQL button when installed, otherwise **Install HeidiSQL** [SPEC l.155; `OpenHeidiSql`] → databases.md#adminer-and-tools
- MongoDB: Authentication switch, mongosh downloaded with the first instance (~63 MB), Database Tools on first Backup or Import (~46 MB), Compass button or **Get Compass** [DU §AI; `OpenCompass`] → databases.md#engines
- Meilisearch: Indexes card, master key on by default, **Copy key** (Master key or Search key), dashboard, dumps as backups, Restore replaces all data, `--upgrade-db` for newer builds of the same line [DU §AO, §BG; `BackupInstance`, `RestoreInstance`, `RefuseDump`, `ReadIndexes`, `ReadSearchKey`, `CopyMeilisearchKey`] → databases.md#engines
- PostgreSQL: initdb UTF8 / C locale, `postgres` trusted on loopback, refuses to run as administrator [DU §N] → databases.md#engines
- Redis: password, persistence, `redis-cli shutdown` on stop [DU §L.4] → databases.md#engines
- Mailpit: own Start, Stop, Restart, Start when PenDevo opens, Build list; PHP `mail()` points at it [SPEC 3.1, DU §AP.5; `StartMailpit`, `StopMailpit`, `RestartMailpit`, `SetSharedStartOnOpen`] → components-services-settings.md#mailpit
- Orphans and leftovers: "Services still running" dialog (**Re-attach** / **Stop**), Settings **Clean up orphans** [P 8; `ReattachLeftovers`, `StopLeftovers`, `StopLeftoverProcess`, `FindOrphans`, `StopOrphans`] → components-services-settings.md#orphans-and-leftovers

## 3. Components

- Components page: only installed builds; tabs with counts and a red badge; search; Folder column; Used by; Size; **Check for new versions**, **+ Install component**, **Open bin\<component>**, **Rescan**, Remove per row [DU §C, §T; `Command::RescanComponents`, `RemoveComponent`] → components-services-settings.md#components
- Install component dialog: tabs per component, search, version list with Installed and End of life marks, "Install the CA bundle too", progress, Cancel, footer "Pick a version to install." [DU §G, §U; `Command::Install`, `CancelTask`] → components-services-settings.md#install-and-remove
- Install order: download + checksum → `.tmp-*` → test run → manifest → rename; cancel at every stage leaves no folder [DU §G.4, R 25.6] → components-services-settings.md#install-and-remove
- Downloads only on user action, HTTPS, SHA-256 (SHA-1 for old PHP archives with an amber note); size caps; zip-slip protection [SPEC, DU §G.5, R 34.11] → components-services-settings.md#install-and-remove
- Check for new versions: all sources at once, "Checking… 5 of 14", Cancel, per-tab "2 new" pill or amber warning with **Try again** [DU §AT; `RefreshCatalog`] → components-services-settings.md#check-for-new-versions
- Version sources: PHP, Node.js, Bun, Composer, Redis, Mailpit, Adminer, cloudflared, Git, MariaDB, MongoDB, Meilisearch refreshed online; Apache, Nginx, MySQL, PostgreSQL built in; `catalog.extra.json` [SPEC l.18, DU §AB, §AD, §AT] → components-services-settings.md#check-for-new-versions
- Old builds: PHP 5.6 to 7.3 (5.6 x64 only), Node.js 10+, MySQL 5.7; amber box "Old build: check before you install" for a missing VC++ runtime, an x86 build, or a PHP series past its end of life [DU §G.7, §K.1; install_component.rs] → components-services-settings.md#install-and-remove
- End-of-life marks from `assets/lifecycle.json` [R 36.1] → components-services-settings.md#components
- Hand-added builds recognised by running the version command, reading the PE header, or the folder name; "added by hand" chip [DU §E, §F] → adding-by-hand.md#components-by-hand
- Needs attention: "Not recognised", "Version unknown", "Can't run: needs VC++ …", "Missing: no {main program} inside" (CLI: "Its main program is gone"), MariaDB in the mysql folder [DU §E, §F, §J.2; builds/] → adding-by-hand.md#needs-attention
- Remove blocked while a project, instance or the Web proxy uses the build; message names them [SPEC l.73] → components-services-settings.md#install-and-remove
- Install the Web proxy (`InstallProxy`); install missing builds of a project (`InstallMissingBuilds`) → getting-started.md#first-start, projects.md#change-versions
- Xdebug DLL removal per PHP series (`RemoveXdebug`) → components-services-settings.md#xdebug-row
- Git for Windows component (selectable on Terminal PATH, newest installed Git for project terminals) [DU §AN, R 31] → components-services-settings.md#terminal-path
- cloudflared component for Sharing; Adminer component; MongoDB Shell and Database Tools components [R 14, DU §K.5, §AI] → components-services-settings.md#components
- Visual C++ runtime detection with a link to Microsoft [DU §E; builds/vcruntime.rs] → troubleshooting.md#a-component-needs-attention

## 4. Services, Terminal PATH, tray

- Services page: Web proxy card and Mailpit card only; the state tag has Not installed, Running, Starting, Waiting, Stopping, Crashed, Stopped [DU §Y, R 26.7, R 42.9] → components-services-settings.md#web-proxy
- Web proxy card: status, summary line, Start when PenDevo opens, **Open localhost**, **Reload**, **Config**, **Log**, **Stop** [SPEC 3.1; `StartProxy`, `StopProxy`, `ReloadProxy`] → components-services-settings.md#web-proxy
- Web proxy: one Nginx on 127.0.0.1:80 routing `<domain>` to the project's backend port; own WebSocket, timeout and redirect rules; reload queue (200 ms gather, `nginx -t`, one reload); failed test keeps the old config [SPEC l.199-221, R 12.3] → components-services-settings.md#web-proxy
- Default page lists projects; stopped project page; proxy auto-restart (3 per 60 s) [SPEC l.217-221] → components-services-settings.md#web-proxy
- Port 80 busy: "The Web proxy did not start. Port 80 is in use by {program} (PID {pid}). Stop it, or pick another Web proxy port in Settings › Web and domains."; for PID 4 the HTTP.sys hint with `netsh http show servicestate`; the program that holds `[::1]` is named in a warning [SPEC l.222; DU §BW.4] → troubleshooting.md#a-port-is-in-use
- Service log dialog (tabs per file, Follow, Clear view, Open file, Show in folder) [SPEC 3.4] → components-services-settings.md#service-logs
- Terminal PATH page: rows PenDevo command, PHP, Composer, Node.js, Bun, MySQL/MariaDB, PostgreSQL, Redis, cloudflared, Git; None or a build; chips PenDevo / Not from PenDevo / Not found in new terminals; junctions in `<data>\path`; nothing on PATH by default [DU §S, §AN.5; terminal_path.rs `PathSlot`; `SetPathSlot`] → components-services-settings.md#terminal-path
- "System PATH wins" with **Remove from system PATH…** (UAC); "Another folder wins" with **Put PenDevo first** [DU §S; `RemoveFromSystemPath`, `PutPathFirst`] → components-services-settings.md#terminal-path
- The `pendevo` command row: Off/On, copies `pendevo-cli.exe` as `<data>\path\pendevo\pendevo.exe`; Copy AI rules box [DU §AQ, §AV; `SetPendevoCommand`] → components-services-settings.md#the-pendevo-command
- Pipe security: another Windows account serving the pipe is detected; **Try again** [DU §BI.1; `AttachCommandPipe`, `RetryCommandPipe`] → troubleshooting.md#the-pendevo-command-cannot-reach-pendevo
- Moved data folder: Terminal PATH entries repaired with an info toast [DU §BI.4] → components-services-settings.md#terminal-path
- Tray icon: left click opens, right-click menu (Open PenDevo, Projects ▸, Services ▸, Stop all projects, Quit PenDevo), tooltip counts, Windows notifications [DU §R, R 16] → components-services-settings.md#the-tray
- When the window is closed: Ask each time / Keep running in tray / Stop everything and quit; "Quit PenDevo?" dialog with "Don't ask again" [DU §R; settings.rs `CloseAction`] → components-services-settings.md#the-tray
- Closing: "Stopping services" view, tasks cancelled first, order projects → proxy → Mailpit → instances; "Close anyway" after 2 minutes [DU §X; `StopAllForExit`, `SessionEnding`] → components-services-settings.md#stopping-services
- Single instance: a second start brings the first window to the front, or names the running folder [MT G8, P 7.8g] → getting-started.md#first-start
- Sleep and resume: timers pause, 10 s grace, re-check; MySQL stopped gracefully when Windows ends the session [P 7.8c; `PowerSuspend`, `PowerResume`] → troubleshooting.md#after-the-pc-sleeps
- Toasts: info and success fade after 5 s, warnings after 8 s, errors stay until dismissed; taskbar flash for a new error; copy icon (report) on warnings and errors [P 7.8a; `CopyNotice`] → components-services-settings.md#toasts-and-shortcuts
- Keyboard shortcuts: Ctrl+N, Ctrl+F, Ctrl+L, Esc, Ctrl+S [SPEC UI rule 19] → components-services-settings.md#toasts-and-shortcuts
- Window opens 1100×640 (also the minimum), size and position remembered [SPEC UI rule 14] → getting-started.md#first-start

## 5. Domains, DNS, local HTTPS

- Domain suffix (Settings › Web and domains): `.localhost` or a reserved suffix; built-in DNS server on 127.0.0.1:53 only while the suffix is not `.localhost` [SPEC l.208-210, domains.rs] → components-services-settings.md#settings-web-and-domains
- DNS rule (NRPT): **Set up** and **Remove** run one elevated command (one UAC prompt); state read without administrator; shown as set up, missing, set up for another suffix [SPEC l.211, DU §BI.3; `SetUpDnsRule`, `RemoveDnsRule`] → projects.md#the-domain-suffix
- Local HTTPS: **Set up HTTPS** makes the PenDevo CA and asks Windows to trust it; per-project certificates; HTTPS port (443); http still answers; **Remove**; **Renew**; "Valid until" line [DU §M, §AX, §BH; `SetUpHttps`, `RemoveHttps`, `RenewHttps`] → projects.md#local-https
- CA is name-constrained to the suffix and `.localhost`; project certificates remade daily when close to expiry [DU §BH, R 36.3] → projects.md#local-https
- PHP, Node.js and Bun trust the CA (cacert bundle, `NODE_EXTRA_CA_CERTS`); PHP sees `HTTPS=on` [README] → projects.md#local-https
- Firefox needs `security.enterprise_roots.enabled=true` [README] → troubleshooting.md#the-browser-warns-about-the-certificate

## 6. Sharing

- Share on the internet… dialog: public warning every time; **Quick link** (random trycloudflare address) or **Your domain**; needs the project running, the Web proxy running and cloudflared installed [DU §O; `StartShare`] → projects.md#sharing
- Shared bar: Copy link, QR popup, Open, **Check again**, **New link**, **Stop sharing** [DU §O.4, R 36.14; `StopShare`, `CheckShare`, `NewShareLink`] → projects.md#sharing
- Settings › Web and domains › Sharing: **Connect Cloudflare** (browser login, domain, one tunnel `pendevo-<computer>`), **Disconnect**; domain typed when Cloudflare does not name it [DU §O.7; `ConnectCloudflare`, `DisconnectCloudflare`, `SetCloudflareDomain`] → components-services-settings.md#sharing-settings
- Share route hides dot-paths except `.well-known`; ends on Stop, project stop or closing; not restored after restart [R 14, 34.6] → projects.md#sharing
- Hints in the Share dialog: Vite dev server (`public/hot`), older WordPress address [DU §O.3, §M.7] → projects.md#sharing

## 7. The `pendevo` command

- Every subcommand of `pendevo help` (list, describe, start, stop, restart, poweroff, launch, logs, create, config, delete, parked, park, unpark, share, exec, php, composer, npm, npx, node, bun, bunx, db …, components …, ext, version, update, help) → command.md#commands
- Global options `--all`, `--timeout`, `-f/--follow`, `--tail`, `--project`, `--php`, `--node`, `--bun`, `--instance`, `-y/--yes`, `--json` → command.md#options
- JSON envelope `{ok, command, exit_code, result, error}`, ASCII escapes, exit codes 0 to 4 (75 is the update hand-over code of PenDevo's own restart, not of the command), error kinds → command.md#json-and-exit-codes
- Secrets hidden in `describe` and `db create` unless `--show-secrets`, and always in the instance URLs of `list`; `secrets_hidden` in JSON → command.md#secrets
- Opens PenDevo in the tray when it is not running; refuses an elevated terminal; never asks a question [R 22.2, 42.11] → command.md#when-pendevo-is-not-running
- `pendevo help ai` rules for AI tools; `pendevo help --json` → command.md#help-for-ai-tools
- `pendevo live [on|off] [project]`; `live_reload` in `describe` and `config`; `live_skip_paths` shown, never changed [BX 11, BX 12, R 43.6, R 44] → command.md#live
- `pendevo create` reads a repository (PHP, extensions, Node.js, package manager, Apache, databases, Redis, Meilisearch, Mailpit) and says where each choice came from (`--dry-run`) [R 22.9] → command.md#create
- Destructive commands need `--yes`; no command asks a question [help text] → command.md#options

## 8. Settings

- Four tabs General, New projects, Web and domains, Ports and network; one **Save** and **Reset**; dot on a changed tab, red dot on an error that names its tab [DU §V, R 24] → components-services-settings.md#settings
- General: Data folder, Projects folder, Restart projects that were running when PenDevo closed (`restart_running_projects`), When the window is closed (`close_action`), Terminal (`terminal`), Editor (`editor`), Max size of one log file (`max_log_size_mb`), Parked folders, Updates group (`check_for_updates_daily`), links Open PenDevo log / Show logs folder / Copy diagnostics, **Clean up orphans** [settings.rs, DU §V] → components-services-settings.md#settings-general
- New projects: default builds (`defaults.php`, `web_server`, `apache`, `nginx`, `node`, `bun`) shown by folder name; PHP defaults (`php.*`) [settings.rs, DU §T] → components-services-settings.md#settings-new-projects
- Web and domains: Web proxy port (`proxy.port`), Proxy Nginx (`proxy.nginx`), domain suffix, DNS, Local HTTPS (`proxy.https_port`), Sharing [settings.rs] → components-services-settings.md#settings-web-and-domains
- Ports and network: port ranges (`ports.*`), HTTP proxy for downloads (`download_proxy`) [settings.rs] → components-services-settings.md#settings-ports-and-network
- Not in the Settings draft: `mailpit_start_on_open`, `mailpit_build`, `projects_view`, `terminal_path`, `pendevo_command`, `databases_folded`, `schema`, `proxy.nginx_build` (saved by their own pages) [settings.rs] → components-services-settings.md#settings
- "Changed elsewhere" band on Settings [DU §AU] → components-services-settings.md#settings
- Folders next to the exe: `<root>\data` and `<root>\www`; unwritable root falls back to `%LOCALAPPDATA%\PenDevo\`; `PENDEVO_HOME` overrides; path warnings (OneDrive, Dropbox, Google Drive, spaces, non-ASCII, longer than 45 characters) for the data and projects folders, in Settings › General and Copy diagnostics [SPEC l.161-165; DU §BW.1] → getting-started.md#folder-warnings

## 9. Updates

- Daily check (first 1 minute after start, retry in 1 hour after a failure), **Check for updates**, "Update available" box in the sidebar, **Skip this version**, **Update and restart**, rollback, `rolled-back.json` notice [DU §AW, R 27; `CheckForUpdates`, `SkipUpdate`, `InstallUpdate`, `DismissUpdateFailure`] → getting-started.md#updates
- Update installs only when size and SHA-256 match the manifest; pre-releases and drafts skipped; folder must be writable [R 27.1, UC] → getting-started.md#updates
- "Very old" notice after six months, **Hide for 30 days** [DU §AY; `HideOldBuildNotice`] → getting-started.md#updates
- Not code-signed: "Windows protected your PC" and the SHA-256 check [README] → getting-started.md#install

## 10. Logs and diagnostics

- Logs tab per project: source picker (All, one per process), Follow, Clear (view only), Open file, Show in folder, hint box [SPEC l.54, DU §BU.1; `ClearLog`] → projects.md#logs
- Log pipeline: files written directly, rotation by size (default 20 MB, keep 2), 5000-line view buffer, "high log rate" chip [SPEC l.174-188] → projects.md#logs
- Log hints: node-gyp, unresolved `.localhost`, `::1:<port>` MySQL, MySQL connection lost after sleep [SPEC l.137, l.207, l.710] → troubleshooting.md#where-the-logs-are
- **Copy diagnostics** (no passwords, env values or database names) [SPEC l.166; `CopyDiagnostics`] → troubleshooting.md#where-the-logs-are
- `logs\pendevo.log` (a panic is written there as a line starting `panic:`; the code writes no `pendevo-crash.log`, see "Document and code disagree") [SPEC l.692, applog.rs] → troubleshooting.md#where-the-logs-are

## 11. Safety by itself

- Supervision: Job Objects with kill-on-close, restart budget 3 per 60 s for php-cgi and project web servers, crash toast "… stopped unexpectedly (exit code N). Check its log, then restart it." [P 2, P 7.8i] → troubleshooting.md#a-project-does-not-start
- Ports are checked by binding 127.0.0.1; never reused across projects [SPEC Ports] → projects.md#rules-when-you-create-a-project
- Everything listens on 127.0.0.1 only [SPEC] → getting-started.md#first-start
- Exe warm-up read after the first frame (HDD start) [R 42.6b; `exe_warmup.rs`] → troubleshooting.md#pendevo-starts-slowly-on-a-hard-disk
- Re-attach after a PenDevo crash [P 8] → components-services-settings.md#orphans-and-leftovers

---

# Part 2: Rules

Every check PenDevo makes on what you type or pick. Messages are copied from the code as it is
now (`{…}` is filled in by PenDevo). The main guide section for 2.A is
`projects.md#rules-when-you-create-a-project`.

## 2.A Rules when you create a project (New project, `pendevo create`, parked folders)

**A1. Project name.** One to 40 characters: lowercase `a-z`, digits and `-`; no `-` at the start or end.
- Messages: "The name is empty." · "The name is longer than 40 characters." · "Use only lowercase letters a-z, digits and '-'." · "The name cannot start or end with '-'." · "\"{name}\" is used by PenDevo itself; pick another name." (reserved: `proxy`, `pendevo`, `adminer`, `mailpit`, `lib`, `localhost`, and the Windows device names `con prn aux nul com1`-`com9` `lpt1`-`lpt9`).
- Refused: Create is blocked; nothing is made.
- Reason: the name becomes a folder (`etc\<name>`, `logs\<name>`, `projects\<name>`) and the default domain; 40 keeps paths under Windows' 260 characters; the reserved names are PenDevo's own folders and routes or Windows device names.
- [project.rs `validate_name`] → projects.md#rules-name

**A2. Name already used.** "The name {name} is already used by {other}." CLI: "A project named {id} already exists. Give another name with --name, or run pendevo describe {id}." A parked folder gets a number instead (`api-2`); when every number is taken: "The names {id} to {id}-{N} are all used by other projects. Rename the folder to add it."
- Reason: one folder of settings and logs per name. [project.rs `ConflictError`, plan_create.rs, engine/parked.rs]

**A3. Folder must be new or empty** for Blank, Laravel, Next.js, Nuxt, Vite, WordPress, Joomla.
- Message: "{path} is not empty. Use Existing folder to add it as a project." CLI: "{} is not empty. To add the code in it, run pendevo create in that folder without --template (Existing folder); otherwise give an empty or new folder with --folder."
- Existing folder: "{path} does not exist. Pick the folder that holds the project." (form: "Pick the folder that holds the project's code." · "That folder does not exist." · "Pick a folder for the project.")
- Reason: PenDevo never writes over your files. [templates/mod.rs, new_project/form.rs] → projects.md#rules-when-you-create-a-project

**A4. Folder already a project.** "That folder belongs to the project {}." CLI: "{} is already the project {}. Run pendevo describe {} to see it, or pendevo config {} to change it." Case and a trailing backslash are ignored.
- Reason: a folder belongs to one project; only Duplicate shares a code folder, on purpose. [R 42.8] → projects.md#rules-folder

**A5. Existing folder must hold something PenDevo can run.**
- "That folder has nothing PenDevo can run: no composer.json, PHP files, package.json or HTML files. Add the code first, or pick a template."
- "That folder holds a project PenDevo does not run: {}. PenDevo runs PHP, Node.js and Bun projects and static HTML." (Python, Go, Ruby, Rust, Java, .NET)
- CLI, package.json without dev or start script: "{} has a package.json without a dev or start script, so PenDevo does not know how to start the app. Give its start command with --command, such as --command \"node server.js\"; the app must listen on the port in the PORT variable." In a parked folder the project is registered as Not set up instead.
- Changed by itself: the runtime follows the folder (bun.lock → Bun; package.json without PHP files → Node.js; composer.json or `.php` → PHP; only HTML → PHP serving the files). [R 22.8, 42.8, 39.2] → projects.md#rules-existing-folder

**A6. Domain.** Lowercase labels of `a-z`, digits and `-`, 1 to 63 characters each, not starting or ending with `-`. The suffix is added when left out; a typed `.localhost` stays; the name is trimmed and lowercased.
- Messages: "The domain may use a-z, 0-9 and -." · "{domain} needs a suffix, for example {domain}.localhost." · "Add a name in front of .{suffix}." · "{domain}: use lowercase letters a-z, digits and '-' between the dots." · "{domain} is used by PenDevo's Adminer." (`adminer` is the Adminer route)
- [domains.rs `with_suffix`, project.rs `validate_domain`, templates/choices.rs] → projects.md#rules-domain

**A7. Domain and aliases must end in the Settings suffix or in `.localhost`.** "{domain} must end in .{suffix} or .localhost: other names never reach PenDevo and get no certificate." (suffix `.localhost`: "{domain} must end in .localhost: …"). Red under Aliases, Save greyed, red note in the footer. Names already saved are not re-checked; saved aliases keep their spelling.
- Reason: other names never reach the Web proxy and cannot get a certificate. [project.rs `check_domain_ending`, R 34.13, DU §BM, §BO] → projects.md#rules-domain

**A8. Alias list.** Separated by commas or spaces; each is read like a domain. "The alias {} is not a valid name." [choices.rs `parse_aliases`]

**A9. Domain or alias already used.** "{domain} is already used by {other}." and for the `.localhost` twin: "{domain} clashes with {theirs} of {other}: the proxy answers both on {shared}, so only one project could get it. Pick another name." (form: "{name} is used by the project {}." · "{name} clashes with {theirs} of the project {}: the proxy answers both on {shared}.")
- Reason: `shop.test` and `shop.localhost` are one name to the proxy. Saved clashes still load. [project.rs, R 41.6]

**A10. Domain suffix (Settings › Web and domains).** A new suffix must be `.localhost` or one of `.test`, `.example`, `.invalid`, `.internal`, `.local`, `.home.arpa`.
- Form: "Type a domain suffix, for example .test." · "Use one word as the suffix, for example .test (no dots inside)." · "Use only letters a-z, digits and '-' in the suffix." · "The suffix needs 2 to 63 characters." · "The suffix cannot be only digits."
- Other suffix: ".{suffix} is a real top-level domain: browsers would go to the internet for it. Use .test, .localhost, .example, .invalid, .internal, .local or .home.arpa." or ".{suffix} is not kept for local use. Use …" (red, Save greyed).
- A suffix saved before the list keeps working with an amber line. Older rules, still applied to saved suffixes: ".{suffix} opens only over HTTPS in every browser. Pick another suffix, such as .test." · ".{suffix} is a real internet domain; using it would hide real websites. Pick another suffix, such as .test." · ".local is used by mDNS (Bonjour) on the local network."
- A suffix edited by hand in `settings.json` into something unsafe falls back to `.localhost`.
- Reason: browsers open some suffixes only over HTTPS or go to the internet; the CA signs only the suffix and `.localhost`. [domains.rs, settings.rs `load`, DU §BH.5-6] → components-services-settings.md#settings-web-and-domains

**A11. Change of suffix.** A confirmation lists every rename ("No project uses {old_ending} names." when none); domains and aliases are renamed, the proxy reloads, running projects keep running; with local HTTPS on, PenDevo makes a new CA ("Local HTTPS: PenDevo makes a new CA for .{new}. Windows asks twice: to add it and to remove the old one."). [change_suffix.rs]

**A12. Template needs.**
- Laravel needs Node.js: "Laravel needs a Node.js version for Vite. Pick one, or install Node.js in Components." (page: "Required: Laravel builds its CSS and JS with Vite."; "{} is a Laravel project and needs a Node.js for Vite."; CLI "Laravel needs a Node.js for Vite; leave out --node none."). No None in the list for Laravel.
- Laravel needs Composer 2: "Laravel needs Composer 2. Install it in Components." (checked before any download) · "Laravel needs Composer, and the catalog has no Composer version."
- Minimum Node.js, from `assets/templates.json`: Next.js `>=20.9.0`; Vite and Laravel `^20.19.0 || >=22.12.0`; Nuxt `^22.22.3 || ^24.15.0 || >=26.0.0`. Builds that do not fit are left out of New project; a default that does not fit is replaced by the newest that does; note "{who} needs Node.js {}; older builds are not offered." CLI: "The {} template needs Node.js {}, and {} is older. Pick a newer one with --node (pendevo create --list shows them)."
- After the scaffolder: "This {template} needs Node.js {range}; the project uses {version}. Install Node.js {major} in Components and create it again." (create stops, files removed). Blank and Existing folder are never blocked (a note in the project check).
- [templates/mod.rs, requirements.rs, R 29, 36.2]

**A13. Template and runtime.** "The {template} template runs on {needs}. Pick a {needs} version." CLI: "The {} template runs on PHP; leave out --js and --bun." · "The {} template runs on Node.js or Bun; leave out --php and --web-server." · "--php and --web-server go with a PHP project, and this one runs on Node.js or Bun." · "--bun goes with a Node.js or Bun project, not a PHP one." · "--js takes node or bun, not \"{other}\"." · "--vite takes react or vue, not \"{other}\"." · "--vite goes with --template vite." · "There is no template \"{word}\". The templates are {}."

**A14. Missing versions.** "No PHP version is installed or in the catalog." · "No {} version is installed or in the catalog." · "{} {version} is not installed and not in the catalog. Pick another version." · "{kind} {version} is not in the catalog. Check for new versions first." · "Cannot read the latest {cms} release: {message}. Try again later." · "The download of {url} is damaged (expected checksum {expected}, got {actual}). Try again."
- Changed by itself: a build that is in the catalog but not installed is downloaded first, inside the Create task. [engine/project_edits.rs]

**A15. Ports.** "The port must be a number from 1 to 65535." · "Port {port} is used by another program. Pick another port or leave it on Auto." (create) / "Port {} is used by another program. Pick another port." (Save) · "Port {port} is already reserved by {other}. Use Reassign ports." · "Port 0 is not a valid port." · "Port {port} is used twice in this project." · "A PHP project needs at least one PHP worker." · "The web root {} must be a folder inside the project." · Auto: "No free port from {start} upwards. Free some ports or pick another range in Settings."
- Reason: a port is free only when 127.0.0.1 can bind it; a port saved in any project is never given twice; a PHP project reserves one php-cgi port per worker. [project.rs, ports.rs, R 42.8]

**A16. Start with.** CLI: "There is no database instance named {name}. Run pendevo list to see them, or add one on PenDevo's Databases page." · "Several {}{version} instances fit ({}): ask the user which one the project uses, then give it with --start-with NAME (with the other instances it needs)." · a name that no longer exists is skipped: "{project}: Start with names {name}, which is not a database instance any more; it is skipped". [plan.rs, links.rs]

**A17. Web server.** "--web-server takes apache or nginx, optionally with a version: --web-server nginx@1.28, not \"{typed}\"." · "No {} build is installed, and switching does not download one. Name the version to download, such as --web-server {word}@{example}, or install one first: pendevo components install {word}."

**A18. `--write-env`.** "--write-env goes with an existing folder: it fills the .env from the folder's .env.example. Leave it out with --template." · "--write-env had nothing to write: the folder has no .env.example and the project gets no database or service." · ".env.example could not be read, so its services were left out."

**A19. `--web-root`, `--command`.** "--web-root takes a folder inside the project folder, such as public, not \"{root}\"." · "The app must listen on the port PenDevo gives it: put {port} in the command where the port goes, or have the app read the PORT variable." · "PenDevo does not know this framework, so it cannot add the port to the start command: make sure the app listens on the port in the PORT variable (PenDevo sets it), or give the command with --command and {port} where the port goes."

**A20. Parked folders.** Refused: "{} is a whole drive. Park the folder that holds your projects, such as {}." · "{} is PenDevo's own folder. Park the folder that holds your projects." · "{} is in the folder of the project {}, so its subfolders are not projects. Park the folder that holds your projects." · `unpark`: "{} is not a parked folder. {known}"; result "{} is no longer parked. The projects found in it stay; new subfolders are no longer added." Skipped subfolders: "Nothing PenDevo can run yet: no composer.json, PHP files, package.json or HTML files. It is added once it has them." · "PenDevo does not run this kind of project: {}." · "\"{folder_name}\" cannot be a project name: {message} Rename the folder to add it." · "PenDevo cannot read it: {error}." Names starting with `.` or `_` are skipped silently. [api/projects.rs `park_refusal`, engine/parked.rs]

**A21. Delete.** "{name} was not deleted: its code folder {} cannot go to the Recycle Bin: {reason}. Nothing was deleted. The folder can now be deleted for good instead, which cannot be undone." · "{name} was not deleted: its code folder {} could not be deleted: {reason}. Part of it may be gone. Close what still has the folder or a file in it open (a terminal or an editor in the folder) and delete it again." · CLI: "--permanent is only for a code folder the Recycle Bin refused, and it has not refused {name}'s. Run pendevo delete {name} --yes first: …" · "{name} is not in a parked folder, so pendevo delete keeps its code folder {} and --permanent does not apply. Leave out --permanent." · "{name} is being deleted, so it cannot start."
- Reason: a parked project would come back by itself; the Recycle Bin gives an undo. [engine/delete.rs]

**A22. Duplicate.** Same name, domain and port checks; "{name} created. It uses the folder of {source}." · "{source} is not a project any more."

## 2.B Rules when you change a project

- **B1.** "{} changed elsewhere (another page, the tray or the pendevo command) while this change was made, so it was not saved. Look at the new values, then save again." · "{} is starting or stopping. Save again when it is done." · "{} is not a project any more."
- **B2.** "Stop {name} before reassigning its ports." · "Every port of {name} is free. Nothing changed." · "New ports for {name}: {}."
- **B3.** "{name} has no npm or Bun install step. Add one in On start commands." · "{name} is starting or stopping. Try again when it is done." · "{name} reinstalls its dependencies at the next start."
- **B4.** "{name} has no suggested start command." · "{name} has its start command. Press Start to run it."
- **B5. Starting.** "{project} has no start command yet. Set one in On start commands." · "{name} is already running in a terminal ({} PID {}). Stop it with Stop… first." · "The {} build {pin} is missing from the bin folder. Choose another build in the project's settings, or put the folder back." · "{kind} {pin} is not installed. Install it in Components, or choose another version." · "{step} failed with exit code {code}. Its output is in {log}."
- **B6.** "The {} build of {} is missing and its version is not known. Choose another build on the Runtime tab." · "{} {version} is not in the catalog. Install another {} build in Components, then choose it on the Runtime tab."
- **B7. `pendevo config`.** "Nothing changed: {name} already has these settings." · "{name} runs on Node.js or Bun, whose dev server answers every URL itself; --url-rewriting goes with a PHP project." · "{name} runs on Apache, which reads the folder's .htaccess, so --url-rewriting does nothing there; it is for Nginx. Add --web-server nginx to switch." · "{name} runs on {} and has no PHP. A PHP project for the same folder is a new project: pendevo create --folder \"{}\" --php {typed} --name {name}-php." · "{name} runs on Node.js or Bun and needs one; --node none goes with a PHP project." · "{name} is a PHP project; --bun goes with a Node.js or Bun project." · "Give --node or --bun, not both." · "{name} runs on Node.js or Bun and has no web server of its own; --web-server goes with a PHP project." · "{name} was saved, but it did not run again: {error} Run pendevo logs {name} to see why."
- **B8.** URL rewriting on Apache: no control, "Apache reads .htaccess"; the setting is kept. Missing build: **Install** greyed when the catalog lacks that version. [DU §BB.5, §Z]

## 2.C Database instances

- **C1. Instance name.** Rules of A1, dots allowed between characters: "Dots must sit between other characters." · "An instance named \"{name}\" already exists."
- **C2. Port.** "The port must be a number from 1 to 65535." Auto: first free port of the engine's range (MySQL and MariaDB 3307, PostgreSQL 5433, Redis 6380, MongoDB 27018, Meilisearch 7701).
- **C3. Version.** "No {} version is installed. Install one in Components." The version line cannot change once data exists; builds change only within the line: "Stop {name} before changing its build." · "That build is not in the bin folder any more. Rescan in Components and choose again." · "{name} holds {} {line} data, which {} {new_line} cannot open. Choose a {line} build, or add a new instance for {new_line}." · "A data folder opens only with the version line that made it ({line} here). To move to a newer line, add an instance with it, then Backup on this one and Restore from file… on the new one." No switch between MySQL and MariaDB.
- **C4. Start refused.** "{name} cannot start: its {engine} {} build{folder} is not in the bin folder. Install {engine} {} in Components, or choose another {engine} {} build in Config." · "{} cannot start: MongoDB Shell (mongosh) is not installed, and PenDevo needs it to start and stop MongoDB. Click Start on {} to download it (about 63 MB)." · "{} is not empty and holds no MongoDB data. Empty it or pick another instance name." (PostgreSQL and Meilisearch alike) · PostgreSQL run as administrator is refused with a message to open PenDevo again without "Run as administrator".
- **C5. Slow start.** After 20 minutes: "{name} did not start. MySQL {name} took longer than 20 minutes to start, so PenDevo stopped it. See …\mysql-error.log." (stopped, not crashed).
- **C6. Busy.** "{name} {action} while {task} runs. Wait for it to end or cancel it, then try again." · "{name} is busy. Save the config again once it has started or stopped." · "{name} cannot be removed while a change of its users or databases runs. Try again when it is done." · "{name} is {doing}. Remove it once that has ended." Remove needs the typed instance name.
- **C7. Database name.** MySQL, MariaDB 1 to 64 characters; PostgreSQL, MongoDB 1 to 63; lowercase letters, digits, `_`. "A database name needs 1 to {max} characters." · "Use only lowercase letters, digits and underscores in the database name." · "{name} is a system database of MySQL." (`mysql`, `sys`, `information_schema`, `performance_schema`; PostgreSQL `postgres`, `template0`, `template1`; MongoDB `admin`, `config`, `local`) · "{name} already exists on this instance." · "{name} already has a database named {database}." · "{database} is being created on {name} already."
- **C8. User name.** 1 to 32 characters (PostgreSQL 63), lowercase letters, digits, `_`. "A user name needs 1 to {max} characters." · "Use only lowercase letters, digits and underscores in the user name." · "{name} is reserved; pick another user name." (`root`, `pendevo_admin`, names starting `mysql`; PostgreSQL `postgres`, `public`, `pg_…`, names starting `pendevo_import_`; MongoDB `pendevo_admin`) · "The user {user} already exists." · "{} already has a user named {user}." · "{user} was not created in PenDevo, so PenDevo cannot change it."
- **C9. Passwords.** "The password cannot contain a backslash (\\)." · "The password cannot contain control characters." · "The password is longer than 128 characters." · "The user needs a password. Click New to make one." · root may be empty · Redis: "The password cannot contain spaces or line breaks." · "The password can have at most 128 characters." Reason: a backslash means different things under different `sql_mode`; PenDevo's own passwords are 20 letters and digits.
- **C10. Charset and collation.** "The character set {charset} is not offered; pick {}." · "The collation {collation} is not offered; pick one of {}." · "The collation {collation} does not go with {name}; pick one of {}." · "{picked} is a collation of MySQL 8 and later; this instance runs {} {version}. Pick one of {}." PostgreSQL has no such fields.
- **C11. Access.** "What {user} can use on {name} changed elsewhere while Edit access was open, so nothing was changed. Open Edit access again to see it." · "{user} is not a user of {name} any more, so nothing was deleted." · "Could not delete user {user}: …".
- **C12. Root password.** "{name} has no root password: postgres signs in from this computer without one." · "{name} has no root password: PenDevo signs in as pendevo_admin." · "Start {name} once first; it has no root password yet." · "PostgreSQL has no root password to reset." (MongoDB, Meilisearch alike) · "A running project holds a lock this change needs, and PostgreSQL gave up after {} seconds. Stop the project and try again."
- **C13. Config values.** "max_connections must be between {} and {}." · "log_min_duration_statement must be -1 (off) or a number of milliseconds." · "maxIncomingConnections must be between {} and {}." · "slowOpThresholdMs must be at most {} milliseconds." · "maxmemory-policy {:?} is not a Redis policy. Use one of: {}." · "cacheSizeGB = {text:?} is not a number of GB. Use a number such as 1 or 0.5, or leave it empty." · "cacheSizeGB must be between {MIN} and {MAX} GB." · "max_indexing_memory = {text:?} is not a size. Use a number with a unit, such as 2 GiB or 512 MiB, or leave it empty." · "max_indexing_memory must be at least 1 MiB." · "max_indexing_threads must be a number from {} to {}, or empty." · "{setting} = {value:?} is not a valid size. Use a number with K, M or G, such as 128M." (PostgreSQL: "kB, MB or GB, such as 128MB.") · "{setting} must be at least {}." Red in the footer; Save greyed. An override file cannot change the port, data folder, listen address or logs; an unknown option stops the start and is named in the log.
- **C14. Meilisearch restore file.** "`{file}` is not a Meilisearch dump. Nothing was restored; pick a .dump file made by Backup or by Meilisearch."

## 2.D Backup, import, restore, drop

- **D1. Files.** "Give the full path of the file, such as C:\dumps\shop.sql, or pick it with Browse." · "Pick a .sql, .sql.gz or .zip file." · "Pick a .archive.gz, .archive or .zip file (a zipped mongodump folder)." · "{file} is gone, so it cannot be restored. Pick a backup on the Backups card." · "{file} holds {} .sql files; it must hold exactly one." · "{file} is not a whole zip file ({error})." · "{file} is not a whole gzip file ({error}): it may be cut short or damaged." · "{file} holds no .bson files, so it is not a zipped mongodump folder."
- **D2. Wrong dump.** "{file} is a {other} dump, and a {name} database cannot load it. Pick a {} dump." · "{file} is not an SQL dump: it holds bytes that are not text." · "{file} is not a pg_dump file: its first lines have no \"-- PostgreSQL database dump\" line." · "{file} is not a mysqldump or mariadb-dump file: its first lines have no \"-- MySQL dump\" or \"-- MariaDB dump\" line." · "{file} is not a mongodump archive: it does not start as one."
- **D3. Import user.** "Say which one the import runs as." · "No user of {} was chosen for the import, so nothing was loaded." · "Create a user with access to {db} first. Users with access to all databases cannot import." Never `root`, `postgres` or `pendevo_admin`; the dump reaches only what that user can open and the user owns what it creates.
- **D4. Busy.** "{database} cannot be imported into while {task} runs. Wait for it to end or cancel it, then try again." · "{database} cannot be backed up while the import into {database} runs. …" · "{database} cannot be backed up while it is being dropped." · "{database} is being backed up already." · "{file} cannot be deleted while {task} runs. Wait for it to end, then try again." · "{database} cannot be dropped while {task} runs. …" · "{database} is being dropped on {name} already, so it was not dropped again." · "{database} is not on {name} any more, so nothing was dropped." · "{name} has no database named {database}." · "Start {name} first, then try again." · "{name} is not a MySQL, MariaDB, PostgreSQL or MongoDB instance."
- **D5. Safety layers** (Restore, and Import with Drop all tables). "There is not enough free disk space on {}: about {} is needed (the database for the backup made first{}) and {} is free. Free some space, then try again." · "The backup made first did not read back whole, so it was removed and nothing was changed: {message}" · "The trial load failed, so nothing was changed. {message}" · "{check} exists already, perhaps left from an earlier check. Drop it on the Databases page (or with `pendevo db drop {check} --yes`), then try again." · "{message} PenDevo put the backup made first back, so the database is as it was before." · "{message} Putting the backup made first back failed too: {error} Restore it by hand." · "The backup before the import failed, so nothing was imported. {message}" · only the last 5 safety backups per database are kept.
- **D6. Confirmations.** "Every table in {db} will be deleted before the import." · "The backup is loaded on top of what is in {db} now; nothing is dropped first." · "A backup is made first, so you can restore it." · "No backup will be made. This cannot be undone."
- **D7. Drop.** No backup is made; typed name; "A project is using {database}; stop it and try again." (MySQL, MariaDB). `pendevo db drop --no-backup` is a usage error (exit 2).
- **D8. Backups.** "Backed up {database} to {file}." · "Cannot delete the backup {file}: {error}" · "{file} is not a backup of {name}." · "MongoDB Database Tools are not installed and not in the catalog. Check for new versions in Components, then try again."
- **D9. PostgreSQL import.** "Skipped {skipped} line(s) that switch databases or set owners and grants."; `psql` older than 13.22, 14.19, 15.14, 16.10 or 17.6 is refused (`\restrict`); an untrusted extension needs "create them first as postgres". [DU §N.5, R 34.4]
- **D10. Greyed.** Restore greyed: instance stopped ("Start the instance first"), backup or import running, or the database gone ("{db} no longer exists. Create it with + Create database, then Restore."). Delete backup: "Wait for the backup of {db} to end".

## 2.E Components, builds, extensions

- **E1. Folders.** Builds live in `<data>\bin\<component>\<folder>`; folders keep the name they were downloaded with; the version is read by running the build's version command, then its PE header, then the folder name; PenDevo never renames or deletes your folders.
- **E2. Main file expected.** PHP `php-cgi.exe`; Apache `bin\httpd.exe`; Nginx `nginx.exe`; MySQL `bin\mysqld.exe`; MariaDB `bin\mariadbd.exe`; Redis `redis-server.exe`; PostgreSQL `bin\postgres.exe`; MongoDB `bin\mongod.exe`; Mailpit `mailpit.exe`; Node.js `node.exe`; Bun `bun.exe`; Composer `composer.phar`; CA bundle `cacert.pem`; Adminer `adminer.php`; cloudflared `cloudflared.exe`; Git `cmd\git.exe`; Meilisearch `meilisearch.exe`; MongoDB Shell `bin\mongosh.exe`; Database Tools `bin\mongodump.exe`. [builds/mod.rs]
- **E3. Needs attention.** "Not recognised: no php-cgi.exe inside." · "Not recognised: This is MariaDB: put it in the mariadb folder" / "This is not MariaDB: MySQL goes in the mysql folder" · "Not recognised: {dll} is missing from the folder" · "Cannot run: it needs the {} {} runtime ({dll} is missing). Install it from Microsoft, then run pendevo components rescan." · "PenDevo cannot tell its version; rename the folder to include it, then run pendevo components rescan." · t’t run:", "Not recognised:", "Version unknown:"). Recognition runs again only for changed folders; **Rescan** runs it for all.
- **E4. Remove.** "{folder} is not in the {} folder any more." · "{folder} is used by {}. Switch them to another build first." · "{folder} cannot be removed while {task} runs. Wait for it to end or cancel it, then try again." · "Xdebug is on in {}. Turn it off there first." · "{extension} is loaded by {}. Stop it first."
- **E5. Install.** "{what} installed." · "{what} failed. {message}" · "Waiting for another download of this build". Downloads: HTTPS only (redirects too); 30 s without bytes fails; the HTTP proxy of Settings is used; SHA-256 checked (old PHP archives SHA-1, amber box); size caps (catalog size +5 % +1 MiB; 64 MiB Xdebug; unpacked at most 50× the archive); links that leave the folder are skipped. A version already in `bin` cannot be picked again.
- **E6. PECL.** "PenDevo has no {extension} build for PHP {series}." · "The {extension} download does not match its SHA-256 (expected {expected}, got {actual})." · "The {extension} zip has no php_{extension}.dll." · "The {extension} zip cannot be read: {message}" · "The {extension} zip unpacks to more than {limit}, far more than the extension needs, so it was not installed." · "{} {} is installed in {php_label}. Turn it on in a project's PHP tab." · "PHP {} has no extension {name} ({from}), and PenDevo has no PECL build of it for this PHP. The project is created without it (a warning only); tell the user, as the project may not run without it." Supported: redis, apcu, imagick for PHP 7.4 to 8.6; mongodb 2.5.10 for 8.1 to 8.6, 1.20.1 for 7.4 and 8.0. Files added by hand are not checked against a SHA-256.
- **E7. Check for new versions.** "Checked {sources}: {found}; could not check {}. Open its tab to see why and try again."
- **E8. Web proxy and Mailpit.** "The version list has no Nginx. Check that this PC is online, then open PenDevo again." · "The Web proxy needs Nginx. Install it in Components." · "Mailpit is not installed. Install it in Components." · "The Web proxy did not start. {message}" · "The Web proxy kept its old config. {message}" · "Mailpit did not start. {error}"

## 2.F Settings fields

- **F1.** A wrong field greys Save, gives the tab a red dot, and the message names the tab: "{name} is not a port (1 to 65535)." · "the HTTPS port must differ from the Web proxy port." · "The settings were not saved: port {port} is in use by {program} (PID {pid}). Pick another {Web proxy port or HTTPS port}." · "The settings were not saved: a shared project uses Web proxy port {port}. Stop sharing, then change the port." · "Mailpit needs two ports: SMTP / inbox, for example 1025 / 8025." · "{name} is a size such as 512M or 1G." · "max_execution_time is a number of seconds (0 for no limit)." · "date.timezone is empty; UTC is a safe choice." · "Max size of one log file is a number of MB, at least 1."
- **F2. Defaults.** Web proxy port 80, HTTPS port 443; port ranges 8080 web, 3000 Node.js, 9100 php-cgi, 3307 MySQL and MariaDB, 6380 Redis, 5433 PostgreSQL, 27018 MongoDB, 7701 Meilisearch, 1025 and 8025 Mailpit; memory_limit 512M, upload_max_filesize 128M, post_max_size 128M, max_execution_time 300, max_input_vars 1000, display_errors on, date.timezone UTC; log size 20 MB; Terminal Auto; restart projects off; close action Ask; daily update check on; park projects folder on; Mailpit starts with PenDevo.
- **F3. Files.** "{path} is not valid: {message}. Fix the file, or delete it to go back to the defaults." · "Cannot read {path}: {source}" · "Cannot write {path}: {source}"
- **F4. Folders.** "Moving the data folder comes with a later version; a new projects folder applies to new projects." The folder warnings: "The {data folder | projects folder | data and projects folders} {is | are} inside OneDrive: sync locks node_modules and database files. Use a short path outside it, such as D:\PenDevo\." (also Dropbox, Google Drive), "… {has | have} spaces in the path, which break some native module builds. A short path such as D:\PenDevo\ avoids this.", "… characters other than plain English letters in the path (such as é or ü) …", "The {…} path is longer than 45 characters: deep node_modules folders can pass Windows' 260-character limit. …"; an unwritable root falls back to `%LOCALAPPDATA%\PenDevo\` with a one-time notice.
- **F5.** An unknown Terminal choice falls back to Auto; an empty Editor uses the Windows default program.

## 2.G Local HTTPS, DNS, Cloudflare, sharing, WordPress

- **G1. HTTPS.** "Local HTTPS is already set up." · "Port {port} is used by another program. Pick another HTTPS port in Settings › Web and domains, Save, then Set up HTTPS again." · "Local HTTPS was not set up: Windows was not allowed to trust the PenDevo CA." · "Local HTTPS is not set up, so there is no CA to renew." · "The PenDevo CA was not renewed: {error}. The old one still works." · "The CA files do not match. Remove local HTTPS and set it up again." · "This CA can sign the name of any website. Renew it once so it signs only {names}. Windows asks twice; HTTPS keeps working until then." · "This CA does not sign .{suffix} names, so browsers warn on them; .localhost names still work. Renew it for .{suffix}. Windows asks twice." · "Ended on {day}. Renew it now: browsers warn on every project." · "Valid until {day}, {days} days from now" with a warning under 90 days.
- **G2. DNS.** "Windows rule: set up. Browsers and tools find *.{suffix}." · "Windows rule: missing. *.{suffix} does not resolve until it is set up." · "Windows rule: set up for {} — set it up again for .{suffix}." · "Windows rule: could not be read." · "PenDevo's DNS server answers on 127.0.0.1:53." · "PenDevo's DNS server is not running." One UAC prompt for Set up or Remove.
- **G3. Cloudflare.** "Install cloudflared in Components before connecting Cloudflare." · "Cloudflare is connected: projects can be shared on {domain} through the tunnel {}." · "Cloudflare is not connected. {reason}" · "\"{domain}\" is not a domain name, such as example.com." · "\"{host}\" is not a hostname, such as {project}.example.com." · "{host} is not on {domain}, the domain picked when Cloudflare was connected." · "{other} is already shared at {host}." · "Connect Cloudflare in Settings › Web and domains before sharing on your own domain." · "The login took too long. Connect again and pick a domain in the browser." · "The login ended without a certificate. See {}." · "The tunnel could not be deleted ({reason}); delete it in the Cloudflare dashboard under Networks › Tunnels." · "The DNS records of {} still point at the old tunnel; delete them in the Cloudflare dashboard if you no longer need them."
- **G4. Share.** "Start {project} before sharing it." · "Start the Web proxy before sharing: the tunnel goes through it." · "Install cloudflared in Components before sharing." · "{project} is shared at {address}. Anyone with the link can open it." · "{project} is shared at {address}, but the link does not open it yet." · "{project} is no longer shared because it stopped." · "The tunnel for {project} ended. Share it again to get a new address." · "The Cloudflare tunnel did not start. {reason}" · CLI: "{name} is {status}; only a running project can be shared. Start it with `pendevo start {name}`, then run `{again}` again." · "--host shares on your own domain through a Cloudflare account, and none is connected. …" · "Vite's dev server is running (public/hot), so visitors get no CSS or JS. Run `pendevo npm run build` and stop Vite (or delete public/hot) for visitors to see the site as it is." · "{name} is not shared; nothing was stopped." A hostname that already has a DNS record elsewhere is refused.
- **G5. WordPress address.** "{project} has no wp-config.php." · "{path} has no \"stop editing\" line to add the settings before." · "Cannot change {path}: {source}. The file is unchanged; a copy is kept at {backup}." · "{name}: WordPress now uses the address it is opened on." · "{name}: {error} Add WP_HOME and WP_SITEURL to wp-config.php by hand (user guide › Projects › WordPress and a new domain)." A read-only wp-config.php is made writable and then read-only again.

## 2.H Terminal PATH, the command, updates

- **H1. Terminal PATH.** "That {} build is not installed any more." · "{} was taken off the Terminal PATH: its build is not installed any more." · "New terminals now run {} {} for {commands}. Terminals and editors that are already open keep the old PATH until they are reopened." · "{} is your own file, so PenDevo left it alone. PHP in terminals reads it." · "Cannot read your PATH: {error}" · "Cannot change your PATH: {error}" · "{} is not on the system PATH any more." · "{} was removed from the system PATH. Terminals that are already open keep the old PATH." · "{} was not removed from the system PATH. {message}" · "PenDevo cannot tell where it runs from, so the pendevo command cannot be turned on." · "{} is missing next to pendevo.exe, so the pendevo command cannot be turned on. Put it back from the PenDevo download." · "Another Windows account holds the pipe of the pendevo command, so the command cannot reach PenDevo."
- **H2. exec and tools.** "The Node.js build {name} ({}) has no {}. Install that Node.js again on PenDevo's Components page, or pick another one in the project's Runtime tab." · "The Bun build {} has no bun.exe. Install it again on PenDevo's Components page." · a `.cmd` tool in a network folder is refused (map the share to a drive letter); outside a project the Settings builds or `--php`, `--node`, `--bun` are used.
- **H3. CLI input.** `--timeout` at most 86400 s; `--tail` at most 5000 (default 100); `poweroff`, `delete`, `share`, `update`, `db drop`, `db restore`, `db import` without `--append`, `db backups --delete` need `--yes` (otherwise nothing happens, exit 2); `db import --no-backup` only with `--append`; `db restore` takes only backups of that database; `--user` is refused for MongoDB; a version neither installed nor offered exits 4 (`not_found`) and names the nearest; an elevated terminal never opens PenDevo (exit 3, kind `elevated`); relative paths become full paths; JSON is ASCII.
- **H4. Updates.** "GitHub could not be reached ({0}). Check the internet connection and try again." · "GitHub has limited how often this PC may ask. Try again in an hour." · "GitHub answered with HTTP {0}. Try again later." · "PenDevo {version} has no pendevo-manifest.json, so it cannot be installed from PenDevo. See its release page." · "PenDevo {version} cannot be installed: {} is {size} bytes, its manifest says {}." · "PenDevo cannot write to its own folder, {} ({error}). Move the PenDevo folder to a place you can write to (for example D:\PenDevo), or download the new version from the release page and replace the files by hand." The new version has 120 s to say it loaded, else the old one comes back.

## 2.I Project check messages

"Created as {}, but the folder now looks like {}" · "The web root has no index file" (no index.php or index.html in {place}) · "PHP {version} does not fit composer.json" · "vendor/ is missing while composer.json is there" · "node_modules/ is missing; the packages are installed on the next start" · "The start command runs the {script} script, but package.json has no {script} script" · "package.json engines.node {engines}" · "Node.js {version} does not fit this folder" · "{first} is {}'s lockfile, but the project installs with {}" · "Created as {label}, but package.json has {other}, not {package}" · ".env.example is there, .env is not" · "wp-config.php is missing: WordPress is not set up yet, or the file was removed" · "{} points at port {port}, where PenDevo has no {} instance" · "The database {database} is not on {}" · "The app listens on {}; PenDevo gave it {given} through PORT". Each has a hint line (for example "Pick a PHP that fits in Project settings"). [project_check/]

---

# Part 3: Words

Every term the guide uses that a PHP developer may not know: meaning, then an example. The
glossary in `docs/guide/README.md` (step 23.1) lists all of them.

- **Instance**: one running copy of a database engine with its own port and data folder. Example: `mysql-8.4` on port 3307 and `mysql-8.0` on 3308 side by side.
- **Component**: a program PenDevo installs for you or that you copy in (PHP, Nginx, MySQL, Node.js…). Example: PHP 8.4.16 is a component build.
- **Build**: one installed folder of a component. Example: `bin\php\php-8.4.16-nts-Win32-vs17-x64`.
- **Compiler (toolset)**: the Visual C++ version a PHP build was made with, written `vc15`, `vs16` or `vs17` in its name. Example: `php-8.4.16-nts-Win32-vs17-x64`.
- **catalog.extra.json**: your own file that adds versions to the version list; PenDevo reads it and never writes it.
- **Service**: a program PenDevo keeps running, shared by projects. Example: the Web proxy and Mailpit.
- **Web proxy**: the one Nginx on port 80 that sends each domain to its project. Example: `shop.localhost` goes to port 8080.
- **Backend port**: the port the project's own web server or dev server listens on. Example: 8080; you can open it as `http://127.0.0.1:8080`.
- **php-cgi / FastCGI / PHP workers**: PHP runs as `php-cgi.exe` processes that the web server talks to; workers is how many. Example: 4 workers on ports 9100 to 9103.
- **NTS / TS**: Non-Thread-Safe PHP, the build used with FastCGI. Example: `php-8.4.16-nts-Win32-vs17-x64`.
- **x64 / x86**: 64-bit and 32-bit builds. Example: PHP 5.6 offers x86 by default.
- **VC++ runtime (Redistributable)**: Microsoft libraries some builds need. Example: Apache needs the 2015–2022 one.
- **PECL**: PHP's extension repository. Example: `php_redis.dll` from PECL.
- **Extension**: a PHP module loaded from `ext\`. Example: `pdo_mysql`.
- **php.override.ini**: your own php.ini lines for one project, loaded last and never rewritten.
- **Xdebug**: PHP's step debugger; PenDevo downloads the DLL for you. Example: listens on port 9003.
- **Project**: a folder PenDevo runs with its own domain, ports and builds. Example: `shop` in `D:\PenDevo\www\shop`.
- **Template**: how a project is made. Example: Laravel, WordPress, Blank.
- **Blank**: an empty folder with a runtime chosen; you set it up in a terminal.
- **Existing folder**: add code you already have as a project, without changing it.
- **Parked folder**: a folder whose every direct subfolder PenDevo shows as a project. Example: a `git clone` into it appears by itself.
- **New tag**: marks a project found in a parked folder until you open or start it.
- **Not set up**: a Node.js or Bun project that has no start command yet.
- **Running in terminal**: a project whose app was started from a terminal, not by PenDevo.
- **Start with**: database instances a project starts first. Example: `mysql-8.4`.
- **On start commands**: install steps and long-running processes a project runs. Example: `composer install`, `npm run dev`.
- **Start page**: the page the Web proxy shows while a stopped project starts when you open its link ("Starting…").
- **Start on first visit**: opening a stopped project's link starts it.
- **Start order**: the order PenDevo starts things when it opens: proxy and Mailpit, instances, then projects.
- **Project check**: the "This project needs a look" report on a project's files. Example: "vendor/ is missing while composer.json is there".
- **Project terminal**: a shell opened in the project folder with its PHP, Composer and Node.js on PATH.
- **Activate script**: `activate.ps1` / `activate.cmd`, which puts a project's builds on PATH in any terminal.
- **Terminal PATH**: the choice of builds that every new terminal gets on PATH. Example: PHP 8.4 and Git.
- **Junction**: a Windows folder link; PenDevo puts junctions in `<data>\path` and puts that folder on your PATH.
- **System PATH / user PATH**: Windows' two PATH lists; the system one wins over yours.
- **The `pendevo` command**: the command-line program (`pendevo-cli.exe`) for scripts and AI tools. Example: `pendevo start`.
- **Command pipe**: the private Windows channel the `pendevo` command uses to talk to the app.
- **Dry run**: show what a command would do without doing it. Example: `pendevo create --dry-run`.
- **JSON output**: machine-readable output of `--json`. Example: `{"ok": true, …}`.
- **Exit code**: the number a command ends with. Example: 0 done, 2 usage error, 4 not found.
- **Secrets hidden**: passwords shown as `••••••` unless `--show-secrets`.
- **Error kind**: the short word that names the cause of a failed command, in `--json` output. Example: `not_found`, `still_running`, `elevated`.
- **Elevated terminal**: a terminal opened with "Run as administrator"; `pendevo` never opens PenDevo from one.
- **stdout / stderr**: the two output streams of a program: the result, and progress lines and errors. Example: `pendevo list --json > list.json` writes only the JSON to the file.
- **Domain suffix**: the ending of every project name. Example: `.localhost` or `.test`.
- **Alias**: another name for the same project. Example: `www.shop.localhost`.
- **`.localhost` twin**: the `.localhost` name that answers beside a custom-suffix name. Example: `shop.localhost` beside `shop.test`.
- **DNS rule (NRPT)**: one Windows rule that sends `*.test` to PenDevo's DNS server. Set up once with one administrator prompt.
- **hosts file**: Windows' file for fixed names; PenDevo does not edit it.
- **Local HTTPS / local CA**: a certificate authority PenDevo makes and Windows trusts, so `https://shop.localhost` has no warning.
- **Certificate / CA**: the proof a browser checks for HTTPS; a CA signs certificates. Example: "PenDevo Local CA".
- **HSTS / HTTPS-only suffix**: suffixes browsers open only over HTTPS. Example: `.dev`.
- **Share / quick link / your domain**: put a running project on the internet. Example: `https://random-words.trycloudflare.com`.
- **cloudflared / tunnel**: Cloudflare's program that carries the share to your PC.
- **Mailpit**: a local mail inbox that catches mail from PHP's `mail()`. Example: SMTP port 1025, inbox on 8025.
- **Adminer**: a web page for MySQL, MariaDB and PostgreSQL that PenDevo opens signed in.
- **HeidiSQL / Compass**: desktop tools for SQL and for MongoDB.
- **Root / pendevo_admin / postgres user**: the engine's own accounts; `pendevo_admin` is PenDevo's private one and cannot be changed.
- **Access**: which databases a user can use. Example: "All databases, including new ones".
- **Backup / safety backup**: a `.sql.gz` copy of a database; a safety backup is made before a restore or a destructive import.
- **Restore / Import**: load a backup, or any dump, into a database.
- **Dump**: a text file of SQL that rebuilds a database. Example: `shop.sql`.
- **Trial load**: loading a file into a temporary database first to see that it works.
- **DPAPI**: Windows' way to encrypt a secret for your account; PenDevo stores passwords that way.
- **Master key (Meilisearch)**: the key every request needs. Example: `MEILISEARCH_KEY` in `.env`.
- **Scout**: Laravel's search package; PenDevo prints its `.env` lines.
- **Override file**: your own config lines for an instance or project that PenDevo reads and never rewrites. Example: `my.override.ini`.
- **Rescan**: ask PenDevo to look at `bin` again.
- **Needs attention**: a build in `bin` that PenDevo cannot use yet, with the reason.
- **End of life (EOL)**: a version that no longer gets fixes.
- **LTS**: a Node.js release with long support.
- **SHA-1**: an older and weaker checksum than SHA-256. PHP's website publishes only this one for its oldest builds. Example: `sha1sum.txt`.
- **SHA-256**: a checksum that proves a download is the file PenDevo expected. Example: `Get-FileHash`.
- **SmartScreen ("Windows protected your PC")**: Windows' warning for unsigned programs; More info → Run anyway.
- **Data folder**: `<root>\data`, where PenDevo keeps builds, settings, logs and databases.
- **Projects folder**: `<root>\www`, where new projects go.
- **Tray**: the notification-area icon; PenDevo can keep running there when the window is closed.
- **Orphan / leftover**: a process from `bin` that no PenDevo session owns; a leftover is one from the last session.
- **Re-attach**: let the new PenDevo supervise services left from a crash.
- **Job Object**: a Windows way to end a program and everything it started together.
- **Composer**: PHP's package manager. **npm / pnpm / yarn / Bun**: JavaScript package managers and runtime.
- **Lockfile**: the file that pins installed packages. Example: `composer.lock`, `package-lock.json`.
- **corepack**: Node.js' tool that provides pnpm and yarn.
- **Vite / HMR / `public/hot`**: the dev server and its hot reload; Laravel writes `public/hot` while Vite runs.
- **URL rewriting**: how a URL that is not a file is answered. Example: Laravel sends it to `index.php`.
- **`.htaccess`**: Apache's per-folder rules; Nginx does not read it.
- **Web root**: the folder the web server serves. Example: `public`.
- **Framework / scaffolder**: the PHP or JS framework and the tool that makes its files. Example: `create-vite`.
- **Duplicate**: a second project on the same code folder with another PHP or Node.js version.
- **Pin**: the build a project is tied to. Example: PHP 8.4.15.
- **Task**: a long job PenDevo shows with progress and Cancel.
- **Toast**: a short message in the corner of the window.
- **Diagnostics**: a report you can copy for a bug report; it holds no passwords.
- **Port**: a network door number. Example: 80, 3307.
- **Loopback (127.0.0.1)**: the address that stays on your PC; everything PenDevo runs listens only there.
- **UAC**: the Windows prompt that asks for administrator rights.
- **WP_HOME / WP_SITEURL**: WordPress settings for its address; PenDevo adds them to `wp-config.php`.
- **Moved-elsewhere ("Changed elsewhere")**: a page you edit was changed by another page or by the `pendevo` command meanwhile.

---

# Document and code disagree

The code wins in every case; each line says what the guide will state.

1. Project names: the plan and roadmap list `proxy`, `adminer` and Windows device names as refused; the code also refuses `pendevo`, `mailpit`, `lib`, `localhost`, names over 40 characters and names starting or ending with `-`.
2. Nuxt needs Node.js: design-updates says "Nuxt 22+"; `assets/templates.json` says `^22.22.3 || ^24.15.0 || >=26.0.0`.
3. Domain suffix: the spec says suffixes on the HSTS list, real TLDs and `.local` are refused; the code accepts only `.test`, `.example`, `.invalid`, `.internal`, `.local`, `.home.arpa` (and `.localhost`) for a new suffix. The older rules apply only to a suffix saved earlier.
4. Updates: the spec says "Check for updates" runs only on click and nothing is installed; the code has a daily check, Update and restart, Skip this version and rollback.
5. Dropping a database: spec 2.x, design-updates §L.5, §AI.5, §AJ.2 say a backup is made first; §BV and the code make none (Import with Drop all tables and Restore still back up).
6. Meilisearch master key: §AO says off by default; §BG and the code say on by default, also for old instances.
7. Local CA validity: §M and §AX say ten years (and a 2036 date); §BH says three years (project certificates are remade when close to expiry).
8. Blank PHP: manual-test B1 says a one-line `index.php` is written; the spec and §AG.3 say nothing is written.
9. Out of scope in the spec: local HTTPS, Cloudflare sharing, MariaDB, PostgreSQL, MongoDB and the tray icon are built.
10. Node.js start timeout: spec State machine says 60 s; the Node tab default is 120 s.
11. Log rotation default: one spec table says about 50 MB; Settings default is 20 MB.
12. Composer 1.x: milestone 28.3b keeps the newest 1.x; milestone 29.1 removes it (Composer 2 only; Laravel refuses Composer 1).
13. Start while running in a terminal: the spec describes a dialog ("Stop it and start here" / "Keep it"); it was never built. The app shows the toast "{name} is already running in a terminal ({} PID {}). Stop it with Stop… first."
14. The roadmap table shows milestone 42 as Planned; its section shows 42.0 to 42.12 built and 42.13 deferred.
15. "Show older versions" switch: removed (§K.6), brought back (§AB.2), removed for good (§AD.5); the code has none.
16. Settings: "Check for updates" sits in the Updates group, not under Editor and logs (§V is outdated).
17. Instance rows: 28 px (§AP.1), 26 px (§AP.8), 30 px (§AP.9, roadmap 37.8); 30 px is current.
18. Manual test A1 says "Nginx ticked and locked" in Install the basics; the app asks for Nginx in the Install the Web proxy dialog first and the basics box has nothing ticked.
19. Web proxy start on open: the features list put proxy.start_on_open under Settings › Web and domains; it is the tick box on the Services card, saved by its own command, not by Settings **Save**.
20. Port 80 busy: the spec says the app names the owner (PID) and gives an http.sys / IIS hint; the code said only "Port 80 is in use by another program." plus the [::1] owner in a warning. Fixed in roadmap 23.7a (§BW.4): the owner and its PID are named, with the HTTP.sys hint for PID 4.
21. Folder warnings (OneDrive, Dropbox, spaces, non-ASCII, long paths): the spec and diagnostics expect them; the code filled no warning. Fixed in roadmap 23.7a (§BW.1).
22. Terminal PATH chip: the list said "Not found"; the app says "Not found in new terminals".
23. Toast lifetimes: the list said success and info fade; the code gives info and success 5 s, warnings 8 s, errors stay.
24. The Services "Waiting" tag (42.9) is built (the header said it was left out).
25. Update-check and install error texts: the page getting-started.md covers the install ones; the check errors are on components-services-settings.md.
26. Fixed in roadmap 23.7a (§BW.2, §BW.3, §BW.5, §G.7): the first-run welcome line existed only in the preview fixture (now the app shows it); the "high log rate" chip of the spec was not drawn (now in the Logs tab); old texts ("Read-only and custom privileges come after the MVP.", "Add a MySQL or Redis instance", `data\<name>` in Add instance, "Settings › Network", "Settings > Defaults" in the `pendevo` help, "1 folders need attention"); the `pendevo` help did not list the error kinds `unreachable` and `program_not_found`; §G.7 said "PHP < 7.4, Node < 16" where the code looks at the VC++ runtime, x86 and end of life.

# Features I was unsure about

- Dev-only or test-only previews (design-preview mode) are not features and are left out.
- `Command::Tracked` (request ids used by the command pipe) is internal; listed only in the second pass.
- `schema`, `nginx_build` and the pinned-build records are stored data, not features; mentioned once under Settings.
- The "tray menu limited while loading" and "Windows notification on first hide" are small behaviours; included under 4.
- `catalog.extra.json` (hand-extended version list) exists in the code and spec; listed under Components, but the guide may call it advanced.

---

# Second pass: what it caught

How it was done: a script (kept out of the repository) read the `Command` enum in
`crates/core/src/api/commands.rs` (110 variants, nested ones included), the Settings structs in
`crates/core/src/settings.rs` (every field and sub-field), the 42 help topics of
`crates/cli/src/help/mod.rs` and the options of the CLI help, and looked for each name in Part 1
to 3 as written. The first draft missed the names below; each is now on the list under the
heading shown.

## 12. Added by the second pass (features)

- `StartProject`, `StopProject`, `RestartProject`: Start, Stop and Restart of a whole project (row buttons, the tray's Projects menu, `pendevo start|stop|restart`; Restart on a Crashed project also opens the browser) → projects.md#project-list
- `SaveProject`: **Save and restart** on the project page; also used by `pendevo config` → projects.md#project-page
- Setting `proxy.domain_suffix` (Settings › Web and domains) → components-services-settings.md#settings-web-and-domains
- Setting `parked_folders` (the other parked folders, Settings › General › Parked folders, `pendevo park`) → projects.md#parked-folders
- Port range `ports.fastcgi` (first php-cgi port, 9100), `ports.postgresql` (5433), `ports.mailpit_smtp` (1025) and `ports.mailpit_ui` (8025) → components-services-settings.md#settings-ports-and-network
- PHP default `php.date_timezone` (UTC) → components-services-settings.md#settings-new-projects
- `pendevo db list` (each instance's databases and their sizes), `pendevo db export` (a dump to a file; same as a backup to a path), `pendevo components list` (installed and downloadable builds, EOL, LTS, size, problems), `pendevo components refresh` (Check for new versions) → command.md#db, command.md#components
- `pendevo db create --password P` (own password; without it PenDevo makes one), `--no-user` (no user), `--charset`, `--collation` (MySQL and MariaDB only) → command.md#db
- `pendevo db restore --latest` (newest backup of the database), `--quick` (restore and import: skip the trial load; not with `--append`), `--drop-tables` (the default; still accepted) → command.md#db
- `pendevo config --keep-site-address` (with `--domain`, leave wp-config.php as it is) and `--start-on-open on|off` → command.md#config
- `pendevo share --stop` (ends a share, needs no `--yes`) and `pendevo update --check` (ask GitHub, install nothing) → command.md#share, command.md#update

## 13. What the pass found that is not a feature gap

- `Command::Tracked`, `AttachCommandPipe`, `CopyNotice`, `ReadSearchKey` and the other engine-only plumbing commands are listed in 1 to 9 only where a user sees their effect.
- Names found in the code but absent from every document: the `Command` variants `RefuseDump`, `ReadIndexes`, `ReadSearchKey`, `RetryCommandPipe`, `HttpAnswered`, `CheckProjectNow` (all documented in code comments only); the reserved project names `pendevo`, `mailpit`, `lib`, `localhost` (see Document and code disagree, 1).
