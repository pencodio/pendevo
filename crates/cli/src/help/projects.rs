//! The help of the project commands: list, describe, start, stop, restart, poweroff,
//! launch, logs, create, config, delete and share.

/// Returns the help of a project command.
///
/// * `topic` - the command's word, as [`super::help_topic`] returns it.
///
/// Returns the text, or `None` when `topic` is not one of these commands.
pub(super) fn help(topic: &str) -> Option<String> {
    let text = match topic {
        "list" => "\
pendevo list: projects, database instances, the Web proxy and Mailpit, with
status and URL.

Usage: pendevo list [--json]

--json result: {\"projects\": [{\"name\", \"status\", \"runtime\", \"url\", \"folder\",
  \"share_url\" (the public address while shared, else null)}],
  \"instances\": [{\"name\", \"engine\", \"version\", \"port\", \"status\", \"url\"
  (as Copy URL gives it, with the password shown as ••••••)}],
  \"services\": [{\"name\" (proxy, mailpit), \"status\", \"version\", \"port\",
  \"https_port\", \"url\"}]}
A status is running, starting, stopping, stopped or crashed; a project can also
be not_set_up or in_terminal, an instance initializing (its first start),
restarting or restoring, a service not_installed.

Next: pendevo start NAME, or pendevo describe NAME --json for one project.

Examples:
  pendevo list
  pendevo list --json
"
        .to_owned(),
        "describe" => "\
pendevo describe: a project's URLs, ports, builds, databases and logins,
log files, and what needs a look in it.

Usage: pendevo describe [project] [--show-secrets] [--json]
  --show-secrets   print the databases' passwords; without it they are hidden
                   (shown as ••••••, also in URLs)
  Without a project: the project of the current folder.

--json result: {\"name\", \"status\", \"error\",
  \"problems\": [{\"code\", \"severity\" (problem, note), \"text\", \"found\", \"hint\"}],
  \"folder\", \"parked\": {\"folder\", \"found\", \"new\", \"changed\"},
  \"web_root\", \"url_rewriting\": {\"setting\", \"mode\", \"reason\"},
  \"live_reload\", \"live_skip_paths\", \"hints\", \"watch_script\" (see pendevo
  help live),
  \"runtime\", \"urls\", \"direct_url\", \"url_note\", \"local_url\", \"share_url\",
  \"ports\": [{\"role\", \"port\"}],
  \"builds\": [{\"component\", \"version\", \"folder\"}], \"start_with\",
  \"databases\": [{\"instance\", \"engine\", \"version\", \"status\", \"host\", \"port\",
  \"user\", \"password\", \"databases\", \"url\", \"logins\": [{\"database\", \"user\",
  \"password\", \"url\"}: per database, the user and URL Copy URL gives]}],
  \"log_folder\",
  \"logs\": [{\"process\", \"label\", \"path\"}], \"secrets_hidden\"}
secrets_hidden is true unless --show-secrets was given: each password is then
\"••••••\" (null when the login has none), and the url shows the same mask
where the password was.
url_note says why the urls do not answer and what to open instead, when the Web
proxy is not installed or not running; otherwise it is null.
problems lists what needs a look in the project folder (a missing .env, a PHP or
Node.js version the project does not fit, a missing vendor folder), problems
first, then notes; it is empty when nothing does. code is stable (folder_missing,
php_version, config_database, ...); hint, or null, says what to do. PenDevo only
reports these and never changes the folder.
url_rewriting (null for Node.js and Bun) says what a URL that is not a file does
on a PHP project: mode front-controller (sent to index.php) or files-only (404)
on Nginx, htaccess on Apache (it reads .htaccess); reason says why (\"Laravel
detected\", \".htaccess sends to index.php\", \"Laravel template\", \"no front
controller found\", \"set for this project\"). setting is auto, front-controller
or files-only; change it with pendevo config --url-rewriting. Pretty URLs that
give 404 on Nginx: set front-controller.
parked (null when the folder is in no parked folder) names the parked folder
the project folder is in; found is true when PenDevo added the project from the
folder by itself, new until it is opened, started or changed, and changed once
the owner changed it (one never changed goes away when its folder is deleted);
naming (null when it has its folder's name) says why it got a number (\"Named
api-2: api is used by D:\\PenDevo\\www\\api\").

Next: pendevo start when the status is stopped or crashed; pendevo logs when it
crashed; fix what problems lists; the databases' user and password go into the
project's .env (pendevo db create --write-env writes them without printing
them).

Examples:
  pendevo describe
  pendevo describe shop --json
  pendevo describe shop --show-secrets
"
        .to_owned(),
        "start" | "stop" | "restart" => control_help(topic),
        "poweroff" => format!(
            "\
pendevo poweroff: stop every project, database instance and service, and wait
until they have stopped. PenDevo stays open in the tray. A project started from
a terminal is left running (it is not listed): stop it in that terminal.

Usage: pendevo poweroff --yes [--timeout SECS] [--json]
  --yes            needed: without it nothing is stopped and the exit code is 2
  --timeout SECS   how long to wait (default 120)
  AI tools: power off only when the user asked for it.

{CONTROL_RESULT}
Example:
  pendevo poweroff --yes
"
        ),
        "launch" => "\
pendevo launch: open a project's address in the default browser.

Usage: pendevo launch [project] [--json]
  Without a project: the project of the current folder.

--json result: {\"url\"}

Examples:
  pendevo launch
  pendevo launch shop
"
        .to_owned(),
        "live" => "\
pendevo live: live reload of a PHP project. While the project runs and live reload
is on, PenDevo watches its folder and the open pages update by themselves: a
changed .css file swaps in without a reload, a changed .php, .js, .twig, .html or
.ini file reloads the page. Only on the project's own domains, never through a
share. Turning it on or off is the switch on the project page's Behaviour tab.
Pages whose path starts with one of the project's paths with no live reload
(WordPress /wp-admin, /wp-login.php; Joomla /administrator) never get it; the
command prints that list, and it is changed only on the Behaviour tab.

Usage: pendevo live [on|off] [project] [--json]
  Without on or off: print the setting and where it stands.
  Without a project: the project of the current folder. A project named on or off
  is read as the switch: run the command from its folder instead.
  A Node.js or Bun project is refused (exit code 1): its dev server reloads its
  pages itself.
  Saving is refused (exit code 1) when the project was changed elsewhere at the
  same time; run it again.
  AI tools: with live reload on, an edited page updates by itself, so do not ask
  the user to reload, except on a path with no live reload. Turn it on or off
  only when the user asked; the paths are changed by the user on the project's
  Behaviour tab in PenDevo. If package.json builds the CSS (a build or watch
  script), check a build with pendevo npm run build and edit the source files,
  not the files the build writes.

--json result: {\"name\", \"live_reload\", \"live_skip_paths\", \"state\" (watching,
  waiting, no_proxy, off), \"connected\" (pages open now), \"hints\",
  \"watch_script\": {\"script\", \"command\", \"has_node\"}, \"message\"}
watching: the folder is watched; waiting: it starts when the project runs;
no_proxy: the Web proxy is not running, so pages get no live reload. hints are
sentences about cache plugins and the like that may hide a change, and
watch_script is a package.json script that builds the CSS (add it to On start in
the project page); both are empty or null while live reload is off.

Examples:
  pendevo live
  pendevo live on shop
  pendevo live off --json
"
        .to_owned(),
        "logs" => "\
pendevo logs: the last log lines of a project, a database instance or a service
(proxy, mailpit).

Usage: pendevo logs [name] [--tail N] [-f] [--json]
  Without a name: the project of the current folder.
  --tail N        how many of the last lines to print, at most 5000 (default 100)
  -f, --follow    then keep printing new lines until Ctrl+C (exit code 0)

--json result: {\"lines\": [{\"time_ms\", \"source\", \"text\"}]}, oldest first.
With -f --json: one {\"time_ms\", \"source\", \"text\"} object per line instead.

Next: fix what the lines show, then pendevo restart. AI tools: -f runs until
Ctrl+C, so use --tail instead.

Examples:
  pendevo logs --tail 20
  pendevo logs mysql-8.4 -f
"
        .to_owned(),
        "create" => format!(
            "\
pendevo create: add a folder as a project (Existing folder), or create a new
project from a template, with the choices of PenDevo's New project. The command
is the user's action: builds it needs that are not installed are downloaded
first, as in New project.

Usage: pendevo create [--dry-run] [options]
       pendevo create --list [--json]
  Without --template: the current folder (or --folder) as it is. PHP code
  (composer.json or .php files) runs on PHP; a package.json app on Node.js (Bun
  with a Bun lockfile or packageManager) with its dev or start script; HTML files
  are served as static files. A Python, Go, Ruby, Rust, Java or .NET folder is
  refused (exit 1), and so is a package.json without a dev or start script
  unless --command is given. So are a folder with nothing PenDevo can run, a
  folder that is a project already and a name a project has; a folder that
  does not exist gives exit 4. An unknown framework is created with a warning:
  the app must listen on the port in the PORT variable.
  --template T      {templates};
                    the folder must be empty or new
  --name N          the project name (default: the folder's name; with
                    --template and no --folder, the template's: laravel,
                    or laravel-2 when that is taken)
  --folder F        the project folder, full or from the current folder
                    (default: the current folder; with --template
                    <projects folder>\\<name>)
  --php V           PHP version: 8.3 is the newest 8.3.x installed, else the
                    newest 8.3.x in the catalog (downloaded); default: Settings
                    > New projects, else the newest
  --web-server K    apache or nginx, with a version: nginx@1.28 (default:
                    Settings > New projects; Apache when the folder has
                    .htaccess rewrite rules)
  --node V          Node.js: of a PHP project (none for none), or of a Node.js
                    project
  --js node|bun [V]
                    run on Node.js or Bun, with a version: --js bun 1.3
  --bun V           run on Bun of this version
  --domain D        the domain (default <name>.<suffix>)
  --port P          the backend or app port (default: a free one)
  --start-with A,B  database instances started with it (none for none);
                    Joomla, WordPress and Laravel get the first MySQL or MariaDB
  --command C       the app's start command; {{port}} is replaced with its port
  --web-root R      the served folder inside the project folder (public)
  --vite react|vue  the Vite template's framework (default react)
  --dry-run         print the choices and where each came from; create nothing
  --write-env       copy .env.example to .env when there is none, then write
                    DB_*, REDIS_*, MEILISEARCH_* and MAIL_* (Mailpit) for the
                    instances it gets; a changed .env is kept as .env.bak
  --list            the templates, the builds (installed, to download, default)
                    and the projects folder
  --timeout SECS    how long to wait for downloads and the template (default
                    {create_timeout})

Choices from the repo (an existing folder; an option given wins over them):
  PHP          composer.json config.platform.php, .php-version, require.php,
               composer.lock platform; an installed build that fits comes
               before a newer download
  extensions   ext-* of composer.json require are turned on
               (pendevo ext enable); one PenDevo has no build of is a warning
  Node.js      .nvmrc, .node-version, package.json volta.node, engines.node
  Bun          package.json packageManager bun@V
  packages     packageManager, else the lockfile (npm, pnpm, yarn, bun)
  web server   Apache when .htaccess or public/.htaccess has RewriteRule
  services     .env.example: DB_CONNECTION (mysql, mariadb, pgsql, mongodb),
               MEILISEARCH_HOST; Redis when CACHE_STORE, CACHE_DRIVER,
               SESSION_DRIVER, QUEUE_CONNECTION or BROADCAST_CONNECTION is
               redis, composer.json requires predis/predis, or Docker Compose
               runs a redis image (REDIS_HOST alone does not count); Mailpit
               only when MAIL_MAILER (or MAIL_DRIVER) is smtp; versions
               from the docker-compose.yml (or compose.yaml) images. An
               instance of the same engine and version is reused, else one is
               made; it goes in Start with, and the database (DB_DATABASE, else
               the project name) is created. DB_CONNECTION=sqlite needs no
               instance. Elasticsearch, RabbitMQ, Memcached and the like are
               listed as not provided by PenDevo.
  warnings     an extension or a service PenDevo does not provide is a
               warning only: the project is still created (exit 0) and the
               warning is in the result's warnings

AI tools: use the choices from the repo without asking. Tell the user which
choices are defaults (\"from\": \"default\") and how to change them (pendevo
config). Ask the user only when (1) a build the repo needs cannot be installed
(exit 4), (2) several instances fit (the plan's questions; a create is refused
until --start-with names one), or (3) the repo needs something PenDevo does not
provide (not_provided, or a missing extension): create goes on without it, so
ask after a --dry-run, or tell the user the warnings. Framework steps
(composer install, php artisan key:generate, php artisan migrate, npm install)
are yours to run after it, through pendevo (pendevo composer install).

Next: pendevo start (it returns once the URL answers), then pendevo describe
--json for the URL and database logins.

Versions: check them first with pendevo components list <kind> --json or
pendevo create --dry-run --json. create downloads and checks the builds itself,
and a version PenDevo does not list makes it check that component's official
source once (pendevo components refresh); one the source does not offer either
is refused (exit 4, not_found) with the nearest versions, and a source that
cannot be read gives exit 1 (source_failed or offline). AI tools, in this
order: an installed build that fits (the message names them), then pendevo
update --check (newer PenDevo releases bring new builds; ask the user before
pendevo update --yes), then, only after asking the user, adding the build by
hand (the steps are in the message; then pendevo components rescan).

A framework without a template (Astro, SvelteKit, Remix, Symfony, ...):
scaffold it with its own tool in a new folder, then run pendevo create in it:
  pendevo npm create astro@latest blog
  pendevo npx sv create app
  pendevo composer create-project symfony/skeleton shop

--json result: {{\"created\", \"name\", \"folder\", \"template\", \"runtime\",
  \"domain\", \"port\", \"web_root\", \"processes\", \"start_with\" (each {{\"value\",
  \"from\"}}: from is --php, default, folder, template, ...), \"folder_kind\" (php,
  node, bun, static, new), \"framework\", \"builds\": [{{\"component\", \"version\",
  \"download\", \"size_bytes\", \"from\"}}], \"package_manager\" ({{\"value\",
  \"from\"}}), \"extensions\": [{{\"name\", \"action\", \"from\"}}], \"services\":
  [{{\"service\", \"instance\", \"action\" (reuse, create, start, ask), \"version\",
  \"download\", \"database\", \"from\"}}], \"not_provided\", \"notes\",
  \"questions\", \"env\" ({{\"file\", \"from_example\", \"backup\", \"keys\",
  \"written\"}}), \"url\", \"install\", \"warnings\", \"message\", \"next\"}}
With --list: {{\"templates\": [{{\"word\", \"label\", \"runtime\"}}], \"projects_folder\",
  \"builds\": [{{\"component\", \"installed\", \"downloadable\", \"default\"}}],
  \"instances\"}}

Examples:
  pendevo create --dry-run --json
  pendevo create --write-env
  pendevo create --php 8.3 --web-server nginx
  pendevo create --template laravel --name shop --start-with mariadb-11.8
  pendevo create --command \"node server.js\"
",
            templates = template_words(),
            create_timeout = crate::args::DEFAULT_CREATE_TIMEOUT_SECS
        ),
        "config" => format!(
            "\
pendevo config: print a project's settings, or change them as Save in PenDevo
does. An installed build switches at once and a running project restarts only
what changed; a build in the catalog is downloaded first; a version that is
neither installed nor in the catalog is refused (exit 4) with the nearest ones.

Usage: pendevo config [project] [options] [--json]
  Without a project: the project of the current folder. Without options: print.
  --php V              PHP version (8.3 is the newest 8.3.x)
  --node V             Node.js: of a PHP project (none for none), or switch a
                       Node.js or Bun project to Node.js
  --bun V              switch a Node.js or Bun project to Bun
  --web-server K[@V]   apache or nginx, with a version: nginx@1.28; without
                       one, the installed build PenDevo picks (no download)
  --domain D           the domain; a WordPress site whose address is in its
                       database gets WP_HOME and WP_SITEURL in wp-config.php
  --keep-site-address  with --domain: leave wp-config.php as it is
  --port P             the backend or app port
  --start-with A,B     the database instances it starts with (none for none)
  --start-on-open on|off  start it when PenDevo opens
  --command C          the app's start command ({{port}} is its port; empty
                       removes it)
  --url-rewriting M    a PHP project on Nginx: what a URL that is not a file
                       does (default auto). auto sends it to index.php when
                       the folder looks like Laravel, WordPress, Joomla,
                       Drupal, Symfony or CodeIgniter, or its .htaccess sends
                       to index.php; front-controller (or index-php) always
                       does; files-only gives 404. Refused on Apache, which
                       reads .htaccess (with --web-server nginx it is taken)
  --timeout SECS       how long to wait for downloads and the restart (default
                       {create_timeout})

Database versions: a database instance moves to a newer build of the same
version line (MySQL 8.4.3 to 8.4.6) in its Config on PenDevo's Databases page.
To another line (8.0 to 8.4), add a new instance of that version, then
pendevo db export from the old one and pendevo db import into the new one.

Next: pendevo start (or restart) when it was stopped, then pendevo describe
--json for the new address and builds.

--json result: {{\"name\", \"status\", \"folder\", \"web_root\", \"runtime\",
  \"builds\": [{{\"component\", \"version\", \"folder\"}}], \"web_server\", \"domain\",
  \"aliases\", \"url\", \"port\", \"start_with\", \"start_on_open\",
  \"url_rewriting\" (auto, front-controller or files-only; null for Node.js and
  Bun), \"live_reload\" (null for Node.js and Bun; change it with pendevo live),
  \"live_skip_paths\" (null for Node.js and Bun; changed on the Behaviour tab),
  \"install\", \"processes\", \"changed\", \"message\"}}; \"changed\" names
  each setting as the project page does: \"Runtime › PHP: 8.3.28 → 8.4.15\"

Examples:
  pendevo config
  pendevo config --php 8.3
  pendevo config shop --web-server nginx --port 8085 --json
  pendevo config shop --url-rewriting front-controller
",
            create_timeout = crate::args::DEFAULT_CREATE_TIMEOUT_SECS
        ),
        "delete" => "\
pendevo delete: delete a project as Delete in PenDevo does: a running project is
stopped first, then its settings, generated config, logs and proxy route are
removed. Databases are never dropped. Outside parked folders its code folder is
kept. In a parked folder (pendevo parked) the project is its folder, so the code
folder is moved to the Recycle Bin (restore it there and the project comes back).

Usage: pendevo delete [project] --yes [--permanent] [--timeout SECS] [--json]
  Without a project: the project of the current folder.
  --yes            needed: without it nothing is deleted and the exit code is 2
  --permanent      delete the code folder for good instead; only for a project
                   in a parked folder whose folder the Recycle Bin refused at
                   the last delete (refused otherwise, as in PenDevo)
  --timeout SECS   how long to wait for a running project to stop (default 120)
  AI tools: delete only when the user asked for it. Use --permanent only after
  the Recycle Bin refused and the user agreed: it cannot be undone.

When the Recycle Bin will not take the folder (too large, a network or
removable drive), nothing is deleted: exit code 1 with the error kind
recycle_bin_refused, and the message names the --permanent command. PenDevo
remembers the refusal until the project is started or PenDevo closes.

--json result: {\"project\", \"message\", \"code_folder\" (kept, recycle_bin or
  deleted), \"folder\", \"linked_databases\"}
linked_databases are the instances in the project's Start with; they and their
databases are kept.

Examples:
  pendevo delete shop --yes
  pendevo delete shop --permanent --yes
"
        .to_owned(),
        "parked" => format!(
            "\
pendevo parked: the parked folders, their projects and the subfolders that
did not become one, with why.

Usage: pendevo parked [--json]

{PARKED_ABOUT}
{PARKED_RESULT}
Next: pendevo park FOLDER to add a folder, pendevo unpark FOLDER to stop.

Examples:
  pendevo parked
  pendevo parked --json
"
        ),
        "park" => format!(
            "\
pendevo park: park a folder as Settings > Parked folders does: each of its
subfolders becomes a project, now and whenever one is added.

Usage: pendevo park [folder] [--json]
  Without a folder: the current folder.

{PARKED_ABOUT}
A drive root, PenDevo's own folder and a folder inside a project are refused.
Parking the projects folder again turns its parking back on.

{PARKED_RESULT}
Next: pendevo list to see the new projects, pendevo start NAME to start one.

Examples:
  pendevo park D:\\sites
  pendevo park --json
"
        ),
        "unpark" => format!(
            "\
pendevo unpark: stop parking a folder. The projects found in it stay; new
subfolders are no longer added.

Usage: pendevo unpark [folder] [--json]
  Without a folder: the current folder.

{PARKED_RESULT}
Exit code 4 when the folder is not parked.

Examples:
  pendevo unpark D:\\sites
  pendevo unpark --json
"
        ),
        "share" => "\
pendevo share: share a running project on the internet through a Cloudflare
tunnel, as Share in PenDevo does, and print its public URL once it answers.
While it is shared, anyone with the URL can open the project from anywhere:
its pages, forms and admin. The share ends with pendevo share --stop, when the
project stops, and when PenDevo closes.

Usage: pendevo share [project] --yes [--host NAME | --quick] [--timeout SECS]
                     [--json]
       pendevo share --stop [project] [--json]
  Without a project: the project of the current folder.
  --yes            needed to share: without it nothing is shared and the exit
                   code is 2. --stop needs no --yes
  --host NAME      share at a hostname on your own domain (through the
                   Cloudflare account connected in PenDevo's Settings; the
                   address stays the same next time; PenDevo adds the DNS record)
  --quick          a quick tunnel (a random https://....trycloudflare.com
                   address that changes every time)
  Without either, as Share in PenDevo: while a Cloudflare account is connected,
  the hostname used last time or <project>.<your domain>; otherwise a quick
  tunnel.
  --timeout SECS   how long to wait for the public URL (default 120); a share
                   that has no URL by then is stopped
  --stop           end the share of the project (needs no --yes)
  AI tools: share only when the user asked for it, and tell the user the URL.
  Stop the share when the user no longer needs it.

Once the URL is known, PenDevo opens it itself (for up to 90 s more) and calls
the share working only when the answer comes from the project. When it does
not, the share is kept and the result says reachable: false with the reason;
run the same command again to check again.

The project must be running (pendevo start), the Web proxy running and
cloudflared installed (pendevo components install cloudflared VERSION); the
error says which is missing. A project shared already keeps its URL.

--json result: {\"project\", \"url\", \"kind\" (quick or named), \"hostname\",
  \"already_shared\", \"reachable\", \"reason\" (cloudflare_not_ready,
  name_not_found or no_answer; null when reachable), \"warnings\", \"log\",
  \"message\", \"stop\"}
With --stop: {\"project\", \"was_shared\", \"url\", \"message\"}
warnings say what visitors would find broken (Vite's dev server running, a
WordPress site with a fixed address) and what to do about it.

Examples:
  pendevo share --yes
  pendevo share shop --host shop.example.com --yes --json
  pendevo share --stop shop
"
        .to_owned(),
        _ => return None,
    };
    Some(text)
}

/// Returns the help of start, stop or restart.
///
/// * `word` - `start`, `stop` or `restart`.
fn control_help(word: &str) -> String {
    let (what, note) = match word {
        "start" => (
            "start a project, a database instance or a service, and wait until it\nruns or fails",
            "A project starts the instances in its Start with first, and the Web proxy\nwhen it is installed but stopped. Without the Web proxy the project still runs\non its own port: the output names that address (direct_url, url_note).\nA project counts as started only once its own server and the Web proxy (when\nit runs) give an HTTP answer at its address; any status counts, so a 500 page\nis an answer: open the URL or read pendevo logs to check the page itself.\nA dev server that builds on its first request may need a longer --timeout.\n\nNext: pendevo describe --json for the URLs and database logins; on exit code\n1, pendevo logs --tail 50.\n",
        ),
        "stop" => (
            "stop a project, a database instance or a service, and wait until it\nhas stopped",
            "Stopping a project leaves its database instances running; pendevo poweroff\nstops everything.\n",
        ),
        _ => (
            "restart a project, a database instance or a service, and wait until it\nruns again",
            "A stopped one is started. A project counts as running again once its address\ngives an HTTP answer, as with pendevo start.\n",
        ),
    };
    format!(
        "\
pendevo {word}: {what}.

Usage: pendevo {word} [name | --all] [--timeout SECS] [--json]
  Without a name: the project of the current folder. A name can be a project, a
  database instance or a service (proxy, mailpit); pendevo list shows them.
  --all            every project (one started from a terminal, or without a
                   start command, is skipped: skipped is true and its message
                   says why)
  --timeout SECS   how long to wait (default 120)
{note}
{CONTROL_RESULT}
Examples:
  pendevo {word}
  pendevo {word} shop --json
  pendevo {word} mysql-8.4 --timeout 300
  pendevo {word} --all
"
    )
}

/// The --json result of start, stop, restart and poweroff, and what a failure holds.
const CONTROL_RESULT: &str = "\
--json result: {\"action\", \"targets\": [{\"name\", \"kind\" (project, instance, service),
  \"ok\", \"status\", \"message\", \"url\", \"direct_url\", \"url_note\",
  \"log_lines\": [{\"time_ms\", \"source\", \"text\"}],
  \"problems\": [{\"code\", \"severity\", \"text\", \"found\", \"hint\"}],
  \"skipped\", \"timed_out\"}]}
Exit code 1 when a target did not get there: its message says why and what to do,
log_lines holds the last lines of a crash or of a project that gave no HTTP
answer in time, and problems what needs a look in a project that did not start
(as in pendevo describe; empty otherwise). When only the wait ran out
(timed_out), the error kind is still_running: it goes on in PenDevo.
";

/// What parked folders are, for the help of parked and park (roadmap 39).
const PARKED_ABOUT: &str = "\
In a parked folder every subfolder is a project: one made by hand or by
git clone is added by itself, named after the folder, with the defaults and
what the folder holds (as pendevo create would choose). Nothing is started or
downloaded. Subfolders whose name starts with . or _ are left out, an empty one
waits until it has files. When another project has the folder's name or its
domain, the project gets the next free number (api-2, api-3) and keeps it. The
projects folder is parked by default. pendevo delete of a project in a parked
folder moves its code folder to the Recycle Bin, or it would come back.
";

/// The --json result of parked, park and unpark.
const PARKED_RESULT: &str = "\
--json result: {\"folders\": [{\"folder\", \"projects_folder\", \"reachable\",
  \"projects\": [{\"name\", \"new\", \"naming\"}], \"skipped\": [{\"folder\",
  \"reason\"}]}], \"changed\", \"message\"}
new is true until the project is opened, started or changed in PenDevo; naming
says why a project got a number (null when it has its folder's name); changed
is false when the folder was parked (or not) already.
";

/// Returns the template words `--template` takes, for the create help.
fn template_words() -> String {
    let words: Vec<&str> = pendevo_core::templates::choices::TEMPLATES
        .iter()
        .map(|template| pendevo_core::templates::choices::template_word(*template))
        .collect();
    words.join(", ")
}
