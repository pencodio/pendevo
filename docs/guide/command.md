# The `pendevo` command

The [`pendevo` command](README.md#the-pendevo-command) is a small program for the terminal. It does what the buttons of PenDevo do: it starts and stops projects, makes new ones, changes their versions, creates and restores databases, and installs builds. It is made for two kinds of user:

- **scripts**, for example a `deploy.ps1` that starts a project and waits until it answers;
- **AI coding tools**, such as Claude Code, which can run a command but cannot click a button.

A command never asks a question. It does the work, prints the result and ends with an [exit code](README.md#exit-code). Anything that changes or removes something you own needs `--yes` (see [`--yes`](#yes)). Words in a [glossary](README.md#glossary) link are explained there, each with an example.

<a id="turn-it-on"></a>
## Turn it on

Open **Terminal PATH** in PenDevo and turn the **PenDevo command** switch **On**. PenDevo copies `pendevo-cli.exe` to `<data>\path\pendevo\pendevo.exe` and puts that folder on your PATH, so every **new** terminal knows `pendevo`. Terminals and editors that were open before keep the old PATH until you reopen them. The switch, its messages and the chips that say the command cannot reach PenDevo are in [The pendevo command](components-services-settings.md#the-pendevo-command), on the page about [Terminal PATH](components-services-settings.md#terminal-path).

![The Terminal PATH page with the pendevo command on and Copy AI rules](images/terminal-path-command.png)

To check it, open a new terminal and run:

```
pendevo version
```

It prints the version of the command and, when PenDevo runs, the version of PenDevo (the version, the folder it runs from and its process ID). The shape is:

```
pendevo command <version> (protocol 1)
PenDevo <version> runs from <PenDevo folder> (process <id>)
```

`pendevo version` does not open PenDevo. When PenDevo does not run it says "PenDevo is not running." If a newer release is known, a third line names it. `pendevo --json version` prints the same facts as JSON (see [`--json`](#json-and-exit-codes)).

You can also run `pendevo-cli.exe` straight from the PenDevo folder (the folder that holds `pendevo.exe`) without turning the switch on. It finds the PenDevo next to it.

<a id="how-it-talks"></a>
### How it talks to PenDevo

The command asks the running PenDevo to do the work, through the [command pipe](README.md#command-pipe), a private Windows channel that belongs to your Windows account. Projects, databases and services therefore run inside PenDevo, not inside the terminal: a project that `pendevo start` started keeps running after the command ends. `help` and `version` do not open PenDevo, and neither do `exec` and the tool shortcuts (`php`, `composer`, `npm`, `npx`, `node`, `bun`, `bunx`): those read your [data folder](README.md#data-folder) directly (see [Run a command in a project's environment](#exec)). Every other command opens PenDevo when it is not running (see [below](#when-pendevo-is-not-running)).

<a id="when-pendevo-is-not-running"></a>
## When PenDevo is not running

A command that needs PenDevo opens it for you, in the [tray](README.md#tray), and waits (at most 120 seconds) until it has loaded. Without `--json` it says so on stderr:

```
PenDevo is not running; opening it in the tray...
Starting with PenDevo: proxy; instances mysql-8.4; projects shop.
```

The second line says what PenDevo starts by itself when it opens: the Web proxy and Mailpit when they are set to start, database instances, projects, and projects that were running when PenDevo closed. If services were left from its last session, it says instead "PenDevo found 1 service left running by its last session and starts nothing until you choose Re-attach or Stop in its window (open it from the tray icon)." (see [Orphans and leftovers](components-services-settings.md#orphans-and-leftovers)). When the running PenDevo is another copy than the one the command came with, a note on stderr says so, and the command acts on the running copy.

| Message | When | How to get past it |
|---|---|---|
| PenDevo is not running, and this terminal runs as administrator: PenDevo is never opened from it, because it would run as administrator too. Start PenDevo from the Start menu, or run the command in a terminal that is not elevated. (error kind `elevated`) | The terminal is an [elevated terminal](README.md#elevated-terminal) and PenDevo is not running. Programs that an administrator terminal starts run as administrator too, and PenDevo must not. | Start PenDevo from the Start menu, or use a normal terminal. A PenDevo that already runs answers an elevated terminal as usual. |
| PenDevo is not running, and this command cannot find pendevo.exe (looked for {places}). Start PenDevo, then run the command again. | The command could not find `pendevo.exe` next to it. | Start PenDevo yourself, or put `pendevo-cli.exe` back beside `pendevo.exe`. |
| Cannot open {file}: {error}. Start PenDevo yourself, then run the command again. | Windows refused to start PenDevo. | Start PenDevo yourself. |
| PenDevo is still loading after {n} s. Run the command again in a moment. | PenDevo was found but did not finish loading. | Wait and run it again, or open PenDevo to see why. |
| PenDevo could not load: {message} Open PenDevo to see why. | PenDevo started and failed while it loaded. | Open PenDevo. |
| PenDevo is closing and stops its services. Start it again once it has closed. | You ran the command while PenDevo quit. | Wait until it has closed, then run the command again. |

<a id="commands"></a>
## The commands

`pendevo help` prints all of them. `pendevo help <command>` shows one command's options, its `--json` result and examples, and `pendevo <command> --help` does the same. A command without a name acts on the **project of the current folder**: the project folder itself or any folder inside it. When the folder is in no project, the command says "No PenDevo project holds {folder}. Run the command inside a project folder, or name the project (`pendevo list` shows them)." (exit code 4). `ls`, `desc` and `log` are short forms of `list`, `describe` and `logs`.

| Command | What it does |
|---|---|
| `list` | Projects, databases, the [Web proxy](README.md#web-proxy) and [Mailpit](README.md#mailpit), with status and URL |
| `describe [project]` | A project's URLs, ports, builds, linked databases and log files |
| `start [name]` | Start a project, a database [instance](README.md#instance) or a [service](README.md#service) (`proxy`, `mailpit`), and wait until it runs or fails |
| `stop [name]` | Stop it and wait until it has stopped |
| `restart [name]` | Restart it and wait until it runs again |
| `poweroff` | Stop every project, database and service (needs `--yes`) |
| `launch [project]` | Open a project in the browser |
| `logs [name]` | The last log lines of a project, a database instance or a service |
| `create` | Add the current folder as a project, or create one from a template |
| `config [project]` | Print a project's settings, or change them |
| `live [on\|off] [project]` | Print or change live reload of a PHP project |
| `delete [project]` | Delete a project from PenDevo (needs `--yes`) |
| `parked`, `park [folder]`, `unpark [folder]` | The [parked folders](README.md#parked-folder) |
| `share [project]` | Share a running project on the internet (needs `--yes`) |
| `exec -- <command>` | Run a command in a project's environment |
| `php`, `composer`, `npm`, `npx`, `node`, `bun`, `bunx` | Run that tool on the project's builds |
| `ext [list]`, `ext enable NAME`, `ext disable NAME` | The project's PHP extensions |
| `db <command>` | Databases: `list`, `create`, `drop`, `backup`, `backups`, `restore`, `import`, `export` |
| `components <command>` | Builds: `list`, `install`, `rescan`, `refresh` |
| `version` | The version of the command and of the running PenDevo |
| `update` | Check for a newer PenDevo, or install it (needs `--yes`) |
| `help [command]`, `help ai` | The help, and the rules for an AI tool |

<a id="look"></a>
### Look at things: list, describe, launch, logs

`pendevo list` shows what PenDevo has, in three tables. The names are the sample ones used in this guide:

```
Projects
NAME  STATUS   RUNTIME  URL                     FOLDER
shop  running  php      http://shop.localhost/  D:\PenDevo\www\shop

Databases
NAME       ENGINE       PORT  STATUS   URL
mysql-8.4  MySQL 8.4.3  3306  running  mysql://root@127.0.0.1:3306

Services
NAME     VERSION  PORT     STATUS         URL
proxy    1.30.8   80, 443  running        -
mailpit  -        1025     not installed  -
```

A status is `running`, `starting`, `stopping`, `stopped` or `crashed`. A project can also be `not set up` (a [Not set up](README.md#not-set-up) Node.js project) or `in terminal` (see [Running in terminal](README.md#running-in-terminal)). An instance can also be `initializing` (its first start), `restarting` or `restoring`, and a service `not installed`. A column **SHARED AT** appears while a project is shared. The password of a database URL is hidden (see [Secrets](#secrets)).

<a id="describe"></a>
`pendevo describe [project]` is the command to start with in a project folder. It prints the project's URLs, ports, builds, linked databases and their logins, log files, and what needs a look in the project folder (the [project check](README.md#project-check)):

```
Project        shop
Status         running
Runtime        php
URLs           http://shop.localhost/
Direct URL     http://127.0.0.1:18080/
Folder         D:\PenDevo\www\shop
Web root       D:\PenDevo\www\shop\public
URL rewriting  Send to index.php (Auto: Laravel detected)
Ports          18080 (web server)
               19100 (php-cgi)
Start with     mysql-8.4
Log folder     D:\PenDevo\data\logs\shop

Needs a look
  PHP 8.4.28 does not fit composer.json
    require.php ^8.5
    → Pick a PHP that fits in Project settings

Builds
COMPONENT  VERSION  FOLDER
PHP        8.4.28   D:\PenDevo\data\bin\php\php-8.4.28-nts-Win32-vs17-x64
Nginx      1.30.8   D:\PenDevo\data\bin\nginx\nginx-1.30.8
```

With `--json` the same facts come as fields, among them `problems`: a list of `{code, severity, text, found, hint}`. `severity` is `problem` or `note`; `code` stays the same between versions (`folder_missing`, `php_version`, `config_database`, …); `hint` says what to do, or is `null`. PenDevo only reports these problems and never changes the folder. `url_rewriting` says what a URL that is not a file does on a PHP project on Nginx (see [URL rewriting](projects.md#url-rewriting)). The same problems appear in a failed `pendevo start`. `describe` hides passwords unless you add `--show-secrets` (see [Secrets](#secrets)).

`pendevo launch [project]` opens the project's address in your default browser and prints it.

`pendevo logs [name] [--tail N] [-f]` prints the last lines of the logs of a project, an instance or a service, oldest first, each led by the log it came from. `--tail N` sets how many lines (at most 5000; 100 at first). `-f` (or `--follow`) keeps printing new lines until you press Ctrl+C, and then exits with code 0. An AI tool should use `--tail` and not `-f`, which never ends by itself.

```
pendevo logs --tail 20
pendevo logs mysql-8.4 -f
```

<a id="start-stop"></a>
### Start and stop: start, stop, restart, poweroff

```
pendevo start
pendevo start shop --json
pendevo stop mysql-8.4
pendevo restart --all
pendevo poweroff --yes
```

`start` waits until the thing runs. A project first starts the database instances in its [Start with](README.md#start-with), and the Web proxy when it is installed but stopped. A project counts as started only when its own server and the Web proxy give an HTTP answer at its address. Any answer counts, so a page with a 500 error is an answer: open the URL or run `pendevo logs` to check the page itself. A dev server that builds on its first request may need a longer `--timeout`. `stop` leaves the project's database instances running; `poweroff` stops every project, database instance and service and leaves PenDevo open in the tray. A project that you started yourself in a terminal is not stopped by it: stop it in that terminal. `--all` goes with `start`, `stop` and `restart` and means every project; a project that runs in a terminal, or has no start command, is skipped, and its entry says `skipped`.

The text output is a table of what was done:

```
NAME  KIND     STATUS   URL
shop  project  running  http://shop.localhost/
```

When a target did not get there, a line says why and what to do. For a crash it adds "Last log lines of shop:" and what the project check found. The exit code is then 1. When only the wait ran out, the error kind is `still_running` (see [Exit codes](#json-and-exit-codes)).

<a id="create"></a>
### Create a project: create

`pendevo create` does what **New project** does, with the same choices as options. Without `--template` it adds the current folder (or `--folder`) as an [Existing folder](README.md#existing-folder). With `--template` it makes a new project from a [template](README.md#template). It is your action, so builds that it needs and that are not installed are downloaded first, as in **New project**.

```
pendevo create --dry-run --json
pendevo create --write-env
pendevo create --php 8.3 --web-server nginx
pendevo create --template laravel --name shop --start-with mariadb-11.8
pendevo create --command "node server.js"
```

`--dry-run` prints the choices and where each one came from, and creates nothing. This is the shape of the text, with sample values:

```
Name         shop  (current folder)
Folder       D:\PenDevo\www\shop  (current folder)
Template     existing  (default)
Folder has   PHP code
PHP          8.3.28  (.php-version)
Domain       shop.localhost  (default)
Port         auto  (default)
Extensions   intl: turn on  (composer.json require ext-intl)

Dry run: nothing was created. pendevo create without --dry-run creates shop.
Next: pendevo create
```

Each value is followed by its source in brackets: an option you gave (`--php`), `default`, the `current folder`, or the file of the repository that it was read from (`.php-version`, `composer.json require ext-intl`). That lets an AI tool tell you which choices it took from your code and which are defaults.

For an existing folder PenDevo reads the repository and picks the choices below. A `.env` file is where a PHP or Node.js app keeps its settings, such as `DB_HOST=127.0.0.1`; `.env.example` is the copy that comes with the code.

| What | Where it reads it from |
|---|---|
| PHP | `composer.json` (`config.platform.php`, then `require.php`), `.php-version`, `composer.lock`. An installed build that fits comes before a newer download. |
| PHP extensions | The `ext-*` entries of `composer.json` `require` are turned on, as `pendevo ext enable` does. An extension PenDevo has no build of is a warning. |
| Node.js | `.nvmrc`, `.node-version`, `package.json` (`volta.node`, `engines.node`) |
| Bun | `package.json` `packageManager` of the form `bun@1.3` |
| Package manager | `packageManager`, else the [lockfile](README.md#lockfile) (npm, pnpm, yarn, bun) |
| Web server | Apache when `.htaccess` or `public/.htaccess` has a `RewriteRule` |
| Services | `.env.example` (`DB_CONNECTION` of `mysql`, `mariadb`, `pgsql` or `mongodb`; `MEILISEARCH_HOST`), Redis (when a cache, session, queue or broadcast setting is `redis`, when `composer.json` requires `predis/predis`, or when Docker Compose runs a Redis image), Mailpit (only when `MAIL_MAILER` is `smtp`), and the versions in `docker-compose.yml` or `compose.yaml`. An instance of the same engine and version is reused, else one is made; it goes into **Start with**, and the database (`DB_DATABASE`, else the project name) is created. |

An option you give wins over what the repository says. An extension or a service that PenDevo does not provide (Elasticsearch, RabbitMQ, Memcached and the like) is only a warning: the project is still created and the warning is in the result's `warnings`. A framework without a template (Astro, SvelteKit, Remix, Symfony, …) is made with its own tool, then added: for example `pendevo npm create astro@latest blog`, `cd blog`, `pendevo create`.

`--write-env` copies `.env.example` to `.env` when there is none and writes the `DB_*`, `REDIS_*`, `MEILISEARCH_*` and `MAIL_*` lines for the instances the project gets. A changed `.env` is kept as `.env.bak`. `pendevo create --list` shows the templates, the builds (installed, to download, default) and the projects folder.

The rules for the name, the folder, the domain, the ports and the rest are in [Rules when you create a project](projects.md#rules-when-you-create-a-project). The messages that belong only to the options of `create` and `config` (`--web-server`, `--write-env`, `--web-root`, `--command`) are in [Only for the `pendevo` command](projects.md#rules-command-options). When a version is neither installed nor in PenDevo's list, `create` checks that component's official source once. If the source does not offer it either, it ends with exit code 4 and the kind `not_found`, and names the nearest versions. Then you can try, in this order: an installed build that fits; `pendevo update --check` (newer PenDevo releases bring new builds); and only after asking, a build [added by hand](adding-by-hand.md).

<a id="config"></a>
### Change a project: config

`pendevo config [project]` prints a project's settings, or changes them as **Save and restart** on the project page does. An installed build is switched at once, and a running project restarts only what changed. A build that is in the version list but not installed is downloaded first. A version that is neither is refused with exit code 4 and the nearest ones.

```
pendevo config
pendevo config --php 8.3
pendevo config shop --web-server nginx --port 8085 --json
pendevo config shop --url-rewriting front-controller
```

The options are `--php`, `--node`, `--bun`, `--web-server K[@V]`, `--domain`, `--keep-site-address`, `--port`, `--start-with A,B` (`none` for none), `--start-on-open on|off`, `--command` and `--url-rewriting`. A WordPress site whose address is in its database gets `WP_HOME` and `WP_SITEURL` in `wp-config.php` when you change the domain; `--keep-site-address` leaves `wp-config.php` as it is (see [WordPress and the site address](projects.md#wordpress-address)). `--url-rewriting` takes `auto`, `front-controller` (or `index-php`) or `files-only`, and only a PHP project on Nginx. The `--json` result has a `changed` list that names each setting as the project page does, for example "Runtime › PHP: 8.3.28 → 8.4.15". The refusals of `config` are listed in [Changing a project with pendevo config](projects.md#rules-config-command).

A database instance cannot be changed here. It moves to a newer build of the same version line (MySQL 8.4.3 to 8.4.6) in its **Config** on the Databases page. To another line (8.0 to 8.4), add a new instance of that version, then `pendevo db export` from the old one and `pendevo db import` into the new one.

<a id="live"></a>
### Live reload: live

`pendevo live [on|off] [project]` is the switch of the **Live reload** row on the project page's **Behaviour** tab (see [Live reload](projects.md#live-reload)). While the project runs and live reload is on, PenDevo watches the project's folder and the open pages update by themselves: a changed `.css` file swaps in without a reload, and a changed `.php`, `.js`, `.twig`, `.html` or `.ini` file reloads the page. It works only on the project's own domains, never through a share.

- `pendevo live` prints the setting and where it stands, then the paths with no live reload.
- `pendevo live on` and `pendevo live off` change it, as the switch and **Save** do. The project does not restart; the Web proxy reloads its route. When the project was changed somewhere else at the same moment, the command is refused with exit code 1; run it again.
- The paths with no live reload (see [No live reload on these paths](projects.md#live-reload-skip-paths)) are shown only. No command changes them: open the project page's **Behaviour** tab and edit **No live reload on these paths** there. Pages under them never update by themselves, so an AI tool should not wait for them to reload.
- Without a project name, the command uses the project of the current folder. A project named `on` or `off` would read as the switch: run the command from its folder instead.
- A Node.js or Bun project is refused with exit code 1: "Live reload is for PHP projects; shop-next's dev server reloads its pages itself."

```
pendevo live
pendevo live on blog-wp
pendevo live off --json
```

The text says one of these (with your project's name):

| Text | Meaning |
|---|---|
| Live reload is on for blog-wp: watching the folder, connected to a browser. | At least one page is open and listening. |
| Live reload is on for blog-wp: watching the folder, no page open yet. | PenDevo watches; no page is open. |
| Live reload is on for blog-wp: it starts when blog-wp runs. | The project is not running. |
| Live reload is on for blog-wp: the Web proxy is not running, so pages get no live reload. | Start the Web proxy. |
| Live reload is off for blog-wp. | The switch is off. |

After `on` or `off` the text starts with "Turned live reload on." or "Turned live reload off." While it is on, the output also lists the hints about cache plugins (see [Hints](projects.md#live-reload)) and, when `package.json` has a build script, the [watch script](README.md#watch-script) that you can add to On start in the project page. The text line reads "No live reload on: /wp-admin, /wp-login.php", or "No live reload on: none" when the list is empty. The `--json` result is `{"name", "live_reload", "live_skip_paths", "state", "connected", "hints", "watch_script", "message"}`. `state` is `watching`, `waiting` (the project is not running), `no_proxy` or `off`; `connected` is the number of pages open now; `hints` and `watch_script` are empty or `null` while live reload is off. `pendevo describe` and `pendevo config` show the same `live_reload` and `live_skip_paths` (both `null` for a Node.js or Bun project; in the text they are the rows **Live reload** and **No live reload**); `describe` also gives the hints and the watch script. `pendevo create` makes the same default as New project: on for WordPress, Joomla and PHP Blank or Existing folder, off for Laravel.

<a id="delete-parked"></a>
### Delete and park: delete, parked, park, unpark

`pendevo delete [project] --yes` deletes a project as **Delete project…** does: a running project is stopped first, then its settings, generated config, logs and proxy route are removed. Databases are never dropped. Outside a parked folder the code folder is kept. In a [parked folder](README.md#parked-folder) the project is its folder, so the code folder goes to the Recycle Bin (restore it there and the project comes back). When the Recycle Bin refuses the folder (too large, or a network or removable drive), nothing is deleted: the exit code is 1, the kind is `recycle_bin_refused`, and the message names the command `pendevo delete shop --permanent --yes`, which deletes the folder for good. That cannot be undone.

`pendevo parked` lists the parked folders, their projects and the subfolders that did not become one, with the reason. `pendevo park D:\sites` parks a folder (without a folder: the current one); each subfolder becomes a project by itself. A drive root, PenDevo's own folder and a folder inside a project are refused. `pendevo unpark D:\sites` stops parking a folder; its projects stay. The rules are in [Parked folders](projects.md#parked-folders).

<a id="share"></a>
### Share a project: share

```
pendevo share --yes
pendevo share shop --host shop.example.com --yes --json
pendevo share --stop shop
```

`pendevo share --yes` shares a running project on the internet through a Cloudflare tunnel, as **Share** does, and prints its public URL once it answers. While it is shared, anyone with the URL can open the project from anywhere: its pages, forms and admin. That is why it needs `--yes`, and why an AI tool must run it only when you asked. The share ends with `pendevo share --stop`, when the project stops, and when PenDevo closes. `--stop` needs no `--yes`. `--host NAME` shares at a name on your own domain through the Cloudflare account that you connected in **Settings**; `--quick` makes a quick tunnel (a random `trycloudflare.com` address). Without either, `share` does what **Share** does: the name used last time or `<project>.<your domain>` while an account is connected, otherwise a quick tunnel. `--timeout` is how long to wait for the URL (120 seconds at first); a share that has no URL by then is stopped.

The project must run, the Web proxy must run and cloudflared must be installed; the message says which is missing. The messages and the sharing rules are in [Sharing](projects.md#sharing). The `--json` result has `reachable` (false with a `reason` when the address did not answer with the project) and `warnings` about what visitors would find broken.

<a id="exec"></a>
### Run a command in a project's environment: exec and the tools

```
pendevo php -v
pendevo php artisan migrate
pendevo composer install
pendevo --project shop npm run build
pendevo --node 22 npx create-next-app@latest web
pendevo exec -- git status
pendevo exec --php 8.3 -- php -v
```

`pendevo exec -- <command>` runs a command as in the [project terminal](README.md#project-terminal): the project's PHP, Node.js and Composer first on PATH, `PHPRC`, and the variables of the **Environment** tab. The tools `php`, `composer`, `npm`, `npx`, `node`, `bun` and `bunx` (`bun x`) are shortcuts for it. Everything after the tool goes to it unchanged, so `pendevo php --help` shows PHP's own help. These commands need no running PenDevo; when one runs, they read its data folder. They run in the current folder when it is inside the project (otherwise in the project folder), read the console's input, stop on Ctrl+C, and **end with the command's own exit code**. `--json` only changes the errors of `pendevo` itself.

When a project's build lacks its program, the tool says "The Node.js build of {name} ({folder}) has no {program}. Install that Node.js again on PenDevo's Components page, or pick another one in the project's Runtime tab." or "The Bun build of {name} ({folder}) has no bun.exe. Install that Bun again on PenDevo's Components page, or pick another one in the project's Runtime tab." With `--node` or `--bun` outside a project: "The Node.js build {folder} has no {program}. Install it again on PenDevo's Components page." or "The Bun build {folder} has no bun.exe. Install it again on PenDevo's Components page."

Put the options before the tool: `--project NAME` names the project, and `--php`, `--node` and `--bun` with a version run the tool outside a project on that build (`8.3` means the newest installed 8.3.x). Outside every project the tools use the builds chosen in **Settings** › **New projects**, with PenDevo's terminal `php.ini`. A `.cmd` tool such as `npm` or `composer` is refused in a network folder (`\\server\share`): map it to a drive letter first.

`pendevo ext` lists the PHP extensions of a project as its **PHP** tab shows them, `pendevo ext enable intl` and `pendevo ext disable xdebug --project shop` turn one on or off and save as **Save and restart** does. A name can be typed as `intl`, `php_intl.dll` or `ext-intl`. Enabling a [PECL](README.md#pecl) extension that PenDevo offers for the build (`redis`, `apcu`, `imagick`, `mongodb`) downloads it into the PHP build first. See [Extensions](projects.md#extensions).

<a id="db"></a>
### Databases: db

`pendevo db <command>` does what the Databases page does, on MySQL, MariaDB, PostgreSQL and MongoDB instances, and waits until it is done. Redis and Meilisearch have no databases here. Without `--instance` a command uses the only such instance in the Start with of the current folder's project.

| Command | What it does |
|---|---|
| `db list [instance]` | The databases of each instance, with their size. A stopped instance says how to start it. |
| `db create <name>` | Create a database and a user that gets it; print the host, port, database, user, password, URL and the lines of **Copy › .env lines** on the database's row. `--user`, `--password` (otherwise PenDevo makes one), `--no-user`, `--charset` and `--collation` (MySQL and MariaDB only), `--write-env`. |
| `db drop <name> --yes` | Drop a database. No backup is made and it cannot be undone. |
| `db backup <name>` | Back a database up into `<data>\backups\<instance>` and print the file. |
| `db backups [name]` | PenDevo's backups, newest first, with their kind (Manual, Before drop, Before import, Before restore), size and path. `--delete FILE --yes` deletes one. |
| `db restore <name> (--latest \| <file>) --yes` | Replace a database with a backup. A safety backup is made first and cannot be skipped; the output names it and the command that undoes the restore. `--quick` skips the [trial load](README.md#trial-load). |
| `db import <name> <file> --yes` | Import a dump. The tables are dropped first, after a backup. `--append` imports on top of what is there, without `--yes`; `--no-backup` goes only with `--append`; `--user U` picks the user the dump runs as; `--drop-tables` is the default and is still accepted. |
| `db export <name> <file>` | Write a backup to a file of your own (`.sql.gz`, or `.archive.gz` on MongoDB). The file must not exist yet. |

```
pendevo db create shop --write-env
pendevo db import shop dumps\shop.sql.gz --yes
pendevo db restore shop --latest --yes
pendevo db export shop shop.sql.gz
pendevo db backups shop --json
```

`pendevo db create shop --write-env` writes `DB_CONNECTION`, `DB_HOST`, `DB_PORT`, `DB_DATABASE`, `DB_USERNAME` and `DB_PASSWORD` into the project's `.env` (made from `.env.example` when missing; a changed `.env` is kept as `.env.bak`; other lines stay). The password it writes is the real one, and it is not printed. A restore or an import checks the free disk space and the file, backs the database up, and loads the file into a scratch database first (see [Restore and import](databases.md#import-and-restore) for the safety layers and their messages). The last 5 safety backups of each database are kept. `--user` is refused for MongoDB. `--timeout` is how long to wait (120 seconds at first); the work goes on in PenDevo after that, the exit code is 1 and the error kind is `still_running`.

<a id="components"></a>
### Builds: components

`pendevo components <command>` does what the Components page does.

| Command | What it does |
|---|---|
| `components list [component]` | The installed and downloadable builds of each component, newest first: end of life, LTS and size. The `--json` result has `problem` for a folder that cannot be used and `added_by_hand`. |
| `components install <component> <version>` | Download and install a build, as **Install component** does. A version line (`24`, `8.3`) means its newest release. |
| `components rescan` | Look at `<data>\bin` again, as **Rescan** does: builds copied in by hand are picked up. See [Adding by hand](adding-by-hand.md). |
| `components refresh [component …]` | Check the official sources for new versions, as **Check for new versions** does. |

```
pendevo components list node
pendevo components install node 24
pendevo components rescan
pendevo components refresh
pendevo components refresh node php --json
```

`components rescan` prints one line, and lists the folders that cannot be used with the reason:

```
Scanned bin: 20 usable builds, 1 folder needs attention.
Need attention:
  D:\PenDevo\data\bin\php\xampp: Not recognised: no php-cgi.exe inside.
```

`components refresh` reads every source at the same time and prints one line for each as soon as it is done, then a summary:

```
Node.js                   1.2 s   2 new: 24.24.0, 22.22.1
PHP                       0.8 s   up to date (newest 8.5.1)
MariaDB                   3.1 s   failed: <reason and next step>
Checked 3 sources in 3.1 s: 2 new versions, 1 failed
```

It exits with 1 when a source failed; the sources that were read are still saved. When a version is not in PenDevo's list, `install`, `create` and `config` check that component's source once before they give up (see [Check for new versions](components-services-settings.md#check-for-new-versions)).

<a id="update"></a>
### PenDevo itself: update, version, help

`pendevo update --check` asks GitHub for the newest release, as **Check for updates** in **Settings** does, and installs nothing. `pendevo update --yes` installs it as **Update and restart** does: it downloads the release, checks its size and SHA-256 against the release's manifest, stops every project, database and service, replaces `pendevo.exe` and `pendevo-cli.exe`, starts the new version and starts again what ran. When the new version does not start, PenDevo goes back to the version before by itself (error kind `rolled_back`). PenDevo's folder must be writable. A release that you skipped in **Settings** is installed only when you name it (`pendevo update --yes 0.3.0`). Without `--yes` and `--check`, nothing is installed or checked: the command says what the update would stop (exit code 2) when the last check found a newer release, and otherwise what the last check found. An AI tool must run `update --yes` only when you asked for it. See [Updates](getting-started.md#updates).

`pendevo version` was shown [above](#turn-it-on); its `--json` result also has `update_available`, `release_date` and `old` (see [The "very old" notice](getting-started.md#very-old-notice)).

`pendevo help` is described in [Help for AI tools](#help-for-ai-tools).

<a id="options"></a>
## Options

An option can be written `--timeout 60` or `--timeout=60`. The options of `exec` and the tool shortcuts go before the tool. The options that belong to one command are in its section above. These are the ones that several commands share:

| Option | For | What it does |
|---|---|---|
| `--json` | every command | Print one JSON document on stdout instead of text (see [`--json` and the exit codes](#json-and-exit-codes)). |
| `--all` | `start`, `stop`, `restart` | Every project. |
| `--timeout SECS` | commands that wait | How long to wait. See below. |
| `-y`, `--yes` | `poweroff`, `delete`, `share`, `update`, `db drop`, `db restore`, `db import` (without `--append`), `db backups --delete` | Do it. See below. |
| `-f`, `--follow`, `--tail N` | `logs` | Follow the log, or say how many lines to print first. |
| `--project NAME` | `exec`, the tools, `ext` | The project to run in. |
| `--php V`, `--node V`, `--bun V` | `exec`, the tools | Run outside a project on these builds (`8.3` is the newest installed 8.3.x). |
| `--instance NAME` | `db` | The database instance. |
| `--show-secrets` | `describe`, `db create` | Print the passwords (see [Secrets](#secrets)). |
| `-h`, `--help` | every command | Print the help of the command. |

<a id="yes"></a>
**`--yes`.** A command that stops everything, deletes, shares, updates or replaces a database does nothing without `--yes`. It ends with exit code 2 and a message that says what it would do and which command to run, for example "`pendevo poweroff` stops every project, database instance and service; PenDevo stays open in the tray. Add --yes to do it: `pendevo poweroff --yes`." `--yes` on a command that needs none (`pendevo list --yes`) is refused: "--yes does not go with `pendevo list`: nothing it does needs a confirmation."

<a id="timeout"></a>
**`--timeout`.** A command that waits (a start, a download, a restore) waits for 120 seconds unless it says otherwise: `update` waits 600 seconds, and `create`, `config`, `ext` and `components install` wait 1200 seconds (a template's own tool may be slow). `--timeout` must be a whole number of seconds above 0 and at most 86400 (24 hours); otherwise the message is "--timeout can be at most 86400 seconds (24 hours), not "{text}"." or "--timeout needs a whole number of seconds above 0, not "{text}"." A wait that runs out does not stop the work: it goes on in PenDevo, and the error kind is `still_running`. Check its outcome (`pendevo list`, `pendevo logs`) before you run the command again.

<a id="json-and-exit-codes"></a>
## `--json` and the exit codes

With `--json` a command prints **one** JSON document on stdout and nothing else. Progress lines and errors for people go to [stderr](README.md#stdout-stderr), so a script can read stdout as it is. A command that worked prints:

```json
{
  "ok": true,
  "command": "list",
  "exit_code": 0,
  "result": {}
}
```

where `result` holds the fields that `pendevo help <command>` lists under "--json result". A command that failed prints:

```json
{
  "ok": false,
  "command": "describe",
  "exit_code": 4,
  "error": {
    "kind": "not_found",
    "message": "There is no project named nope. Run `pendevo list` to see the projects."
  }
}
```

`start`, `stop`, `restart` and `poweroff` add `result` to a failure too, so you can read which target failed and its last log lines. The JSON is plain ASCII: a character such as `é` is written as `\u00e9`, so Windows PowerShell 5.1 reads it in any console code page, and every JSON reader turns it back. Relative paths (`.`, `..`, `D:x`) are sent to PenDevo as full paths. Three outputs are not one document: `logs -f --json` prints one `{"time_ms", "source", "text"}` object per line; `exec` and the tool shortcuts print the command's own output; `help --json` prints its document on one line.

The exit code is the number the command ends with, and it is also in the document:

| Exit code | Meaning |
|---|---|
| 0 | Done. |
| 1 | It did not work: a project did not start or stop in time, crashed, gave no HTTP answer in time, or PenDevo does not do this for it. |
| 2 | The command line is wrong. |
| 3 | PenDevo cannot be reached: it could not be opened (or the terminal runs as administrator), it is still loading or closing, or it is another version. |
| 4 | Not found: no project, database or service has that name, the current folder is not inside a project, or a version is neither installed nor offered by its official source. |

`exec` and the tools end with the command's own exit code once it has started. Before that, the codes above apply and the command prints "Error:" and what went wrong.

The `error.kind` is a short word that names the cause (an [error kind](README.md#error-kind)). A script can branch on it:

| Error kind (exit code) | When | How to get past it |
|---|---|---|
| `usage` (2) | The command line is wrong. The message names the mistake and ends with "Run `pendevo help` to see the commands." For example "Unknown option --foo." or "`pendevo start` takes at most one name; "x" is one too many." | Fix the command line. |
| `not_found` (4) | A name, a folder or a version was not found. "There is no project named {name}. Run `pendevo list` to see the projects." | Run `pendevo list`, or run the command inside a project folder. For a version, the message names the nearest ones and says what to do, in order. |
| `refused` (1) | PenDevo does not do this for that project, or the input breaks a rule, for example "A project named shop already exists. Give another name with --name, or run pendevo describe shop." | Read the message; the rules are in [Projects](projects.md#rules-when-you-create-a-project). |
| `failed` (1) | The work did not end as asked: a crash, a failed step, a program that could not start. The message says why and what to do next. | For a project: `pendevo logs --tail 50`. |
| `still_running` (1) | The wait ended (`--timeout`, or Ctrl+C), but the work goes on in PenDevo. | Do not run it again at once. Check the outcome with `pendevo list` or `pendevo logs`, or wait longer with `--timeout`. |
| `source_failed`, `offline` (1) | An official source could not be read, or there is no internet. | Check the connection and the HTTP proxy in **Settings** › **Ports and network**, or try again later (`pendevo components refresh`). |
| `recycle_bin_refused` (1) | `delete` could not move a parked project's folder to the Recycle Bin. | Ask yourself whether the folder may be deleted for good, then add `--permanent`. |
| `rolled_back` (1) | `update --yes` installed a release that did not start, and PenDevo went back to the version before. | Read the message. |
| `no_build` (1) | `exec` or a tool needs a build that is not installed (the project's, or of `--php`, `--node`, `--bun`). | Install it in Components, or pick another version. |
| `program_not_found` (1) | `exec` could not find the program on the project's PATH: "{program} was not found on the PATH of {project}. Install it, or give its full path." | Install it, or give its full path. |
| `not_running` (3) | PenDevo is not running and could not be opened. | See [When PenDevo is not running](#when-pendevo-is-not-running). |
| `elevated` (3) | The terminal runs as administrator, so PenDevo is not opened. | Start PenDevo from the Start menu, or use a normal terminal. |
| `not_loaded` (3) | PenDevo is still loading, or could not load. | Run the command again in a moment, or open PenDevo. |
| `closing` (3) | PenDevo is closing. | Wait, then run the command again. |
| `unreachable` (3) | The command could not talk to PenDevo: "Cannot talk to PenDevo: {error}. Run the command again; if it keeps failing, restart PenDevo." Another Windows account may hold the pipe (see [the chips](components-services-settings.md#the-pendevo-command)). | Run it again, or restart PenDevo. |
| `protocol` (3) | The command and the running PenDevo are not the same version: "This pendevo command speaks protocol {n}, but the running PenDevo {version} speaks protocol 1. Use the pendevo command that came with the running PenDevo, or quit PenDevo and start the new one." | Use the command that came with that PenDevo. |

<a id="secrets"></a>
## Secrets

A terminal log, a shared screen or an AI tool's transcript can end up in places you do not control. So `pendevo describe` and `pendevo db create` show every password and key as `••••••` unless you add `--show-secrets`. That covers the `password` fields, the password inside a connection URL (`mysql://shop:••••••@127.0.0.1:3307/shop`) and, in `db create`, the secret values of the `.env` lines: keys that end in `PASSWORD`, `KEY`, `SECRET` or `TOKEN`, and the password inside a URL value such as `DATABASE_URL`. `pendevo list` always hides the password of an instance's URL (it has no `--show-secrets`). The text output of `describe` and `db create` ends with:

```
Passwords are hidden. Add --show-secrets to print them.
```

With `--json` the field names stay the same. A hidden password is the mask text, a password that does not exist stays `null`, URLs and `.env` lines carry the mask where the password was, and the result has `"secrets_hidden": true` (`false` with `--show-secrets`).

To get a login into the project's `.env` without ever printing it, use `pendevo db create --write-env`: it writes the real password into the file. In PenDevo, the **Copy ▾** menu of a database row (and **Copy .env**, **Copy URL** and **Copy key** on Meilisearch) copies the real values, and `--show-secrets` is for the moment when a tool really needs the password itself (for a config file that PenDevo does not write). An AI tool must never repeat it in its answer.
<a id="help-for-ai-tools"></a>
## Help for AI tools

`pendevo help ai` prints a short block of rules for an AI tool's instructions. Paste it into `CLAUDE.md`, `AGENTS.md` or the tool's own instruction file; PenDevo writes no file. The button **Copy AI rules** on the Terminal PATH page copies the same text (see [Copy AI rules](components-services-settings.md#copy-ai-rules)). The rules tell the tool to:

- start in a project folder with `pendevo describe --json`, and tell you about each problem it lists;
- check versions with `pendevo components list <kind> --json` or `pendevo create --dry-run --json` before it asks for a build, and never fetch PHP or Node.js by other means;
- add `--json` to commands and read `ok`, `result` and `error`, and report each entry of `warnings`;
- run the project's tools through `pendevo` (`pendevo php artisan migrate`, `pendevo composer install`, `pendevo npm run build`);
- treat exit code 1 with the kind `still_running` as "check before you run it again", and exit code 3 with the kind `elevated` as "ask the user to start PenDevo";
- know that with [live reload](projects.md#live-reload) on (`live_reload` in `pendevo describe`), an edited page updates by itself, so it does not ask you to reload; turn live reload on or off (`pendevo live on|off`) only when you asked; and, when `package.json` builds the CSS, check a build with `pendevo npm run build` and edit the source files, not the files the build writes;
- keep secrets out of its answers (see [Secrets](#secrets));
- **never** run `pendevo share`, `pendevo update --yes` or `pendevo poweroff --yes` unless you asked for it, and ask you before `pendevo db restore`, `pendevo db drop`, `pendevo db import` and `pendevo delete`, adding `--yes` only after you agreed.

`pendevo help --json` prints a short map of every command on one line: its usage, options, `needs_yes` (true when the first usage form needs `--yes`) and result fields. `pendevo help <command> --json` gives one command's full help with its examples. A tool can read these instead of the text, and the text of `pendevo help` is made from the same source, so the two do not differ.
