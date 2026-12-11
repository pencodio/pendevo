# PenDevo user guide

PenDevo is a local development environment for Windows. It runs your PHP and Node.js projects with a web server, databases and other services on your own PC. This guide explains how to use it.

## Who this guide is for

You write PHP or web code on Windows. You may know PHP, Composer and npm well, but not PenDevo's own words or some Windows details. Every unusual word is explained where it first appears on a page and is listed in the [glossary](#glossary) below, each with an example. Names of buttons and fields are shown in bold, exactly as the app shows them. Commands and paths are shown in `code`.

## The pages

| Page | What it covers | Status |
|---|---|---|
| [Getting started](getting-started.md) | Download and SHA-256 check, "Windows protected your PC", first start, the data folder, a first project, updates | Written (23.2) |
| [Projects](projects.md) | The rules when you create a project, templates, the project page, live reload, domains and aliases, local HTTPS, parked folders, the project check, Start with, sharing | Written (23.3) |
| [Databases and other instances](databases.md) | MySQL, MariaDB, PostgreSQL, MongoDB, Redis, Meilisearch: instances, users, backups, restore, Adminer, Mailpit | Written (23.4) |
| [Components, services, Terminal PATH, the tray and Settings](components-services-settings.md) | Install and remove builds, the Web proxy and Mailpit, Terminal PATH, the tray, each Settings tab | Written (23.5) |
| [The `pendevo` command](command.md) | What the command is for, how to turn it on, each subcommand with an example (including `pendevo live`), `--json`, `--yes`, `--timeout`, the exit codes and error kinds, how secrets are kept out, Copy AI rules | Written (23.6) |
| [Adding by hand](adding-by-hand.md) | Copying builds into `bin`, the folders PenDevo recognises, builds that need attention, older PHP and Node.js builds, `catalog.extra.json`, PHP extensions from PECL, imagick, removing what you added | Written (23.7) |
| [Troubleshooting](troubleshooting.md) | A port in use, a project that does not start, certificate warnings, components that need attention, folder warnings, the `pendevo` command that cannot reach PenDevo, sleep, a slow hard disk, where the logs are, Copy diagnostics | Written (23.8) |


## For contributors

- Spec: [docs/pendevo-mvp-spec.md](../pendevo-mvp-spec.md)
- Progress: [docs/plan.md](../plan.md) (the MVP, closed) and [docs/roadmap.md](../roadmap.md) (after the MVP)
- Design screens: [design/INDEX.md](../../design/INDEX.md)
- The pictures in this guide are in `docs/guide/images/`. `scripts/guide-screenshots.ps1` makes them again from the app's design-preview mode, which uses sample data only.

## Glossary

<a id="glossary"></a>Every term the guide uses that a PHP developer may not know. Pages link to a term as `README.md#parked-folder`.

<a id="access"></a>**Access**: which databases a user can use. Example: "All databases, including new ones".

<a id="activate-script"></a>**Activate script**: `activate.ps1` / `activate.cmd`, which puts a project's builds on PATH in any terminal. Example: in any PowerShell window, `. 'D:\PenDevo\data\projects\shop\activate.ps1'` (the **Copy activate command** text) makes `php` there the project's PHP.

<a id="adminer"></a>**Adminer**: a web page for MySQL, MariaDB and PostgreSQL that PenDevo opens signed in. Example: **Open Adminer** on a MySQL instance opens the database page already signed in.

<a id="alias"></a>**Alias**: another name for the same project. Example: `www.shop.localhost`.

<a id="backend-port"></a>**Backend port**: the port the project's own web server or dev server listens on. Example: 8080; you can open it as `http://127.0.0.1:8080`.

<a id="backup-safety-backup"></a><a id="backup"></a><a id="safety-backup"></a>**Backup / safety backup**: a `.sql.gz` copy of a database; a safety backup is made before a restore or a destructive import. Example: `shop-2026-12-09.sql.gz` is a backup; PenDevo also makes a safety backup before a restore replaces `shop`.

<a id="blank"></a>**Blank**: an empty folder with a runtime chosen; you set it up in a terminal. Example: a Blank project with Node.js 24 is an empty folder; you run `npm create vite@latest .` in its terminal.

<a id="build"></a>**Build**: one installed folder of a component. Example: `bin\php\php-8.4.16-nts-Win32-vs17-x64`.

<a id="catalog-extra"></a>**catalog.extra.json**: a file of your own, `<data>\catalog.extra.json`, that adds versions to PenDevo's [version list](#version-list). PenDevo reads it and never writes it. Example: it adds Nginx 1.99.1 with its download address, so **Install component** offers it. See [Adding by hand](adding-by-hand.md#catalog-extra).

<a id="certificate-ca"></a><a id="certificate"></a><a id="ca"></a>**Certificate / CA**: the proof a browser checks for HTTPS; a CA signs certificates. Example: "PenDevo Local CA".

<a id="cloudflared-tunnel"></a><a id="cloudflared"></a><a id="tunnel"></a>**cloudflared / tunnel**: Cloudflare's program that carries the share to your PC. Example: a quick link such as `https://random-words.trycloudflare.com` goes through cloudflared to `shop` on your PC.

<a id="command-pipe"></a>**Command pipe**: the private Windows channel the `pendevo` command uses to talk to the app. Example: `pendevo start shop` sends "start shop" through the pipe to the running PenDevo window.

<a id="toolset"></a><a id="compiler"></a>**Compiler (toolset)**: the Visual C++ version that a PHP build was made with, written in its name as `vc15`, `vs16` or `vs17`. Example: `php-8.4.16-nts-Win32-vs17-x64` was made with `vs17` (Visual C++ 2022). A PECL extension must be made with the same one.

<a id="component"></a>**Component**: a program PenDevo installs for you or that you copy in (PHP, Nginx, MySQL, Node.js…). Example: PHP 8.4.16 is a component build.

<a id="composer"></a>**Composer**: PHP's package manager. Example: `composer install` reads `composer.json` and fills `vendor\`.

<a id="corepack"></a>**corepack**: Node.js' tool that provides pnpm and yarn. Example: a project with `"packageManager": "pnpm@9"` gets pnpm through corepack.

<a id="csp"></a>**Content-Security-Policy (CSP)**: a header a page can send that tells the browser which scripts and connections it may use. Example: `script-src 'self'` lets a page run scripts from its own site only; a page whose policy forbids PenDevo's [live reload](#live-reload) script gets no live reload.

<a id="data-folder"></a>**Data folder**: `<root>\data`, where PenDevo keeps builds, settings, logs and databases. Example: `D:\PenDevo\data`, with the builds, backups and logs inside.

<a id="diagnostics"></a>**Diagnostics**: a report you can copy for a bug report; it holds no passwords. Example: **Copy diagnostics** in Settings puts versions, ports and recent log lines on the clipboard, with no passwords.

<a id="dns-rule"></a>**DNS rule (NRPT)**: one Windows rule that sends `*.test` to PenDevo's DNS server. Set up once with one administrator prompt. Example: with the suffix `.test`, `shop.test` resolves on your PC after one **Yes** in the Windows prompt.

<a id="domain-suffix"></a>**Domain suffix**: the ending of every project name. Example: `.localhost` or `.test`.

<a id="dpapi"></a>**DPAPI**: Windows' way to encrypt a secret for your account; PenDevo stores passwords that way. Example: the password of a database user is stored encrypted for your Windows account, so another account cannot read it.

<a id="dry-run"></a>**Dry run**: show what a command would do without doing it. Example: `pendevo create --dry-run`.

<a id="dump"></a>**Dump**: a text file of SQL that rebuilds a database. Example: `shop.sql`.

<a id="duplicate"></a>**Duplicate**: a second project on the same code folder with another PHP or Node.js version. Example: `shop` on PHP 8.2 and its duplicate `shop-84` on PHP 8.4, both on `D:\PenDevo\www\shop`.

<a id="elevated-terminal"></a>**Elevated terminal**: a terminal opened with "Run as administrator", whose programs run with full rights. Example: in one, `pendevo start shop` will not open PenDevo, because PenDevo is never meant to run as administrator.

<a id="end-of-life"></a>**End of life (EOL)**: a version that no longer gets fixes. Example: PHP 7.4 no longer gets security fixes, so it is marked end of life.

<a id="existing-folder"></a>**Existing folder**: add code you already have as a project, without changing it. Example: `D:\code\old-shop` added as a project; PenDevo does not move or edit its files.

<a id="error-kind"></a>**Error kind**: the short word that names the cause of a failed command, in the `error` part of `--json` output. Example: `not_found`, `still_running`, `elevated`.

<a id="exit-code"></a>**Exit code**: the number a command ends with. Example: 0 done, 2 usage error, 4 not found.

<a id="extension"></a>**Extension**: a PHP module loaded from `ext\`. Example: `pdo_mysql`.

<a id="framework-scaffolder"></a><a id="framework"></a><a id="scaffolder"></a>**Framework / scaffolder**: the PHP or JS framework and the tool that makes its files. Example: `create-vite`.

<a id="heidisql-compass"></a><a id="heidisql"></a><a id="compass"></a>**HeidiSQL / Compass**: desktop tools for SQL and for MongoDB. Example: **Open in Compass** opens MongoDB Compass with the instance's connection string.

<a id="hosts-file"></a>**hosts file**: Windows' file for fixed names; PenDevo does not edit it. Example: `C:\Windows\System32\drivers\etc\hosts`; you add no line there for PenDevo.

<a id="hsts-https-only-suffix"></a><a id="hsts"></a><a id="https-only-suffix"></a>**HSTS / HTTPS-only suffix**: suffixes browsers open only over HTTPS. Example: `.dev`.

<a id="http-sys"></a>**HTTP.sys / IIS**: the part of Windows that lets IIS (Microsoft's web server) and other Windows services listen on web ports. It shows up as PID 4. Example: IIS holds port 80 through HTTP.sys, so PenDevo's Web proxy cannot use it.

<a id="htaccess"></a>**`.htaccess`**: Apache's per-folder rules; Nginx does not read it. Example: a WordPress `.htaccess` with rewrite rules works on Apache; Nginx ignores the file.

<a id="instance"></a>**Instance**: one running copy of a database engine with its own port and data folder. Example: `mysql-8.4` on port 3307 and `mysql-8.0` on 3308 side by side.

<a id="job-object"></a>**Job Object**: a Windows way to end a program and everything it started together. Example: when PenDevo stops `shop`, the Job Object ends php-cgi and every process it started.

<a id="json-output"></a>**JSON output**: machine-readable output of `--json`. Example: `{"ok": true, …}`.

<a id="junction"></a>**Junction**: a Windows folder link; PenDevo puts junctions in `<data>\path` and puts that folder on your PATH. Example: `<data>\path\php` points to `bin\php\php-8.4.16-nts-Win32-vs17-x64`, so a new PHP build needs no change to PATH.

<a id="live-reload"></a>**Live reload**: the open pages of a running PHP project update by themselves when you change a file. Example: saving `style.css` swaps the stylesheet in the open page without a reload; saving `index.php` reloads the page. See [Live reload](projects.md#live-reload).

<a id="local-https-local-ca"></a><a id="local-https"></a><a id="local-ca"></a>**Local HTTPS / local CA**: a certificate authority PenDevo makes and Windows trusts, so `https://shop.localhost` has no warning. Example: after **Set up HTTPS**, `https://shop.localhost` opens without a browser warning.

<a id="localhost-twin"></a>**`.localhost` twin**: the `.localhost` name that answers beside a custom-suffix name. Example: `shop.localhost` beside `shop.test`.

<a id="lockfile"></a>**Lockfile**: the file that pins installed packages. Example: `composer.lock`, `package-lock.json`.

<a id="loopback"></a>**Loopback (127.0.0.1)**: the address that stays on your PC; everything PenDevo runs listens only there. Example: `http://127.0.0.1:8080` works on your PC; a colleague on your network cannot open it.

<a id="lts"></a>**LTS**: a Node.js release with long support. Example: Node.js 24 is an LTS line.

<a id="mailpit"></a>**Mailpit**: a local mail inbox that catches mail from PHP's `mail()`. Example: SMTP port 1025, inbox on 8025.

<a id="master-key"></a>**Master key (Meilisearch)**: the key every request needs. Example: `MEILISEARCH_KEY` in `.env`.

<a id="minified"></a>**Minified file (`.min.css`)**: a copy of a stylesheet or script with the spaces and line breaks removed. Example: `style.min.css` is the small copy of `style.css`; a page that loads it does not show a change you make to `style.css`.

<a id="moved-elsewhere"></a>**Moved-elsewhere ("Changed elsewhere")**: a page you edit was changed by another page or by the `pendevo` command meanwhile. Example: you have unsaved edits on a project's page while `pendevo config` changes its PHP; a band offers **Keep my edits** or **Load the new values**.

<a id="needs-attention"></a>**Needs attention**: a build in `bin` that PenDevo cannot use yet, with the reason. Example: a folder in `bin\php\` with no `php-cgi.exe` is listed as needing attention, with the reason.

<a id="new-tag"></a>**New tag**: marks a project found in a parked folder until you open or start it. Example: you `git clone` into a parked folder, and the new project shows **New** until you open or start it.

<a id="not-set-up"></a>**Not set up**: a Node.js or Bun project that has no start command yet. Example: a Node.js project made from a Blank folder that has no `dev` script in `package.json` yet.

<a id="npm-pnpm-yarn-bun"></a><a id="npm"></a><a id="pnpm"></a><a id="yarn"></a><a id="bun"></a>**npm / pnpm / yarn / Bun**: JavaScript package managers and runtime. Example: `npm install`, `pnpm install` and `bun install` each read `package.json` and fill `node_modules`.

<a id="nts-ts"></a><a id="nts"></a><a id="ts"></a>**NTS / TS**: Non-Thread-Safe PHP, the build used with FastCGI. Example: `php-8.4.16-nts-Win32-vs17-x64`.

<a id="on-start-commands"></a>**On start commands**: install steps and long-running processes a project runs. Example: `composer install`, `npm run dev`.

<a id="orphan-leftover"></a><a id="orphan"></a><a id="leftover"></a>**Orphan / leftover**: a process from `bin` that no PenDevo session owns; a leftover is one from the last session. Example: PenDevo crashed while `mysqld.exe` ran; the next start finds it as a leftover.

<a id="override-file"></a>**Override file**: your own config lines for an instance or project that PenDevo reads and never rewrites. Example: `my.override.ini`.

<a id="parked-folder"></a>**Parked folder**: a folder whose every direct subfolder PenDevo shows as a project. Example: a `git clone` into it appears by itself.

<a id="pecl"></a>**PECL**: PHP's extension repository. Example: `php_redis.dll` from PECL.

<a id="the-pendevo-command"></a>**The `pendevo` command**: the command-line program (`pendevo-cli.exe`) for scripts and AI tools. Example: `pendevo start`.

<a id="php-cgi-fastcgi-php-workers"></a><a id="php-cgi"></a><a id="fastcgi"></a><a id="php-workers"></a>**php-cgi / FastCGI / PHP workers**: PHP runs as `php-cgi.exe` processes that the web server talks to; workers is how many. Example: 4 workers on ports 9100 to 9103.

<a id="php-override-ini"></a>**php.override.ini**: your own php.ini lines for one project, loaded last and never rewritten. Example: `memory_limit = 512M` in a project's `php.override.ini` stays after PenDevo rewrites `php.ini`.

<a id="pid"></a>**PID**: the number Windows gives to a running program. Example: `httpd.exe (PID 7120)`; the **Details** tab of the Task Manager lists programs by PID.

<a id="pin"></a>**Pin**: the build a project is tied to. Example: PHP 8.4.15.

<a id="port"></a>**Port**: a network door number. Example: 80, 3307.

<a id="project"></a>**Project**: a folder PenDevo runs with its own domain, ports and builds. Example: `shop` in `D:\PenDevo\www\shop`.

<a id="project-check"></a>**Project check**: the "This project needs a look" report on a project's files. Example: "vendor/ is missing while composer.json is there".

<a id="project-terminal"></a>**Project terminal**: a shell opened in the project folder with its PHP, Composer and Node.js on PATH. Example: **Open terminal** on `shop` gives a shell in `www\shop` where `php -v` shows the project's PHP.

<a id="projects-folder"></a>**Projects folder**: `<root>\www`, where new projects go. Example: `D:\PenDevo\www`, where the new project `shop` becomes `D:\PenDevo\www\shop`.

<a id="re-attach"></a>**Re-attach**: let the new PenDevo supervise services left from a crash. Example: after a crash, **Re-attach** makes the new PenDevo manage the MySQL that is still running.

<a id="rescan"></a>**Rescan**: ask PenDevo to look at `bin` again. Example: you copy a PHP build into `bin\php\`, press **Rescan**, and it appears in Components.

<a id="restore-import"></a><a id="restore"></a><a id="import"></a>**Restore / Import**: load a backup, or any dump, into a database. Example: Restore puts `shop-2026-12-09.sql.gz` back; Import loads a `shop.sql` you got from a colleague.

<a id="root-pendevo-admin-postgres-user"></a><a id="root"></a><a id="pendevo-admin"></a><a id="postgres-user"></a>**Root / pendevo_admin / postgres user**: the engine's own accounts; `pendevo_admin` is PenDevo's private one and cannot be changed. Example: MySQL's `root` is yours to use; `pendevo_admin` is the account PenDevo uses itself.

<a id="running-in-terminal"></a>**Running in terminal**: a project whose app was started from a terminal, not by PenDevo. Example: you ran `npm run dev` yourself in a terminal; the project row shows that it runs there, not under PenDevo.

<a id="scout"></a>**Scout**: Laravel's search package; PenDevo prints its `.env` lines. Example: **Copy .env** on a Meilisearch instance gives `SCOUT_DRIVER=meilisearch` for a Laravel project.

<a id="secrets-hidden"></a>**Secrets hidden**: passwords shown as `••••••` unless `--show-secrets`. Example: `pendevo db create` shows `••••••` for the password unless you add `--show-secrets`.

<a id="service"></a>**Service**: a program PenDevo keeps running, shared by projects. Example: the Web proxy and Mailpit.

<a id="sha-1"></a>**SHA-1**: an older and weaker checksum than SHA-256. PHP's website publishes only this one for its oldest builds. Example: `sha1sum.txt`.

<a id="sha-256"></a>**SHA-256**: a checksum that proves a download is the file PenDevo expected. Example: `Get-FileHash`.

<a id="share-quick-link-your-domain"></a><a id="share"></a><a id="quick-link"></a><a id="your-domain"></a>**Share / quick link / your domain**: put a running project on the internet. Example: `https://random-words.trycloudflare.com`.

<a id="smartscreen"></a>**SmartScreen ("Windows protected your PC")**: Windows' warning for unsigned programs; More info → Run anyway. Example: the first run of `pendevo.exe` shows the warning; choose **More info**, then **Run anyway**.

<a id="start-on-first-visit"></a>**Start on first visit**: opening a stopped project's link starts it. Example: you click a bookmark for a stopped project; PenDevo starts it and the page opens by itself.

<a id="start-order"></a>**Start order**: the order PenDevo starts things when it opens: proxy and Mailpit, instances, then projects. Example: when PenDevo opens, Mailpit and the Web proxy come first, then `mysql-8.4`, then the projects.

<a id="start-page"></a>**Start page**: the page the Web proxy shows while a stopped project starts when you open its link ("Starting…"). Example: you open `https://shop.localhost` while `shop` is stopped; the browser shows "Starting…" and then the site.

<a id="start-with"></a>**Start with**: database instances a project starts first. Example: `mysql-8.4`.

<a id="stdout-stderr"></a><a id="stdout"></a><a id="stderr"></a>**stdout / stderr**: the two output streams of a program. stdout carries the result, stderr carries progress lines and errors. Example: `pendevo list --json > list.json` writes only the JSON to the file; progress lines still show on the screen.

<a id="system-path-user-path"></a><a id="system-path"></a><a id="user-path"></a>**System PATH / user PATH**: Windows' two PATH lists; the system one wins over yours. Example: a XAMPP PHP on the system PATH is found before the PHP you pick in PenDevo, which sits on your user PATH.

<a id="task"></a>**Task**: a long job PenDevo shows with progress and Cancel. Example: installing a PHP build shows as a task with a progress bar and **Cancel**.

<a id="template"></a>**Template**: how a project is made. Example: Laravel, WordPress, Blank.

<a id="terminal-path"></a>**Terminal PATH**: the choice of builds that every new terminal gets on PATH. Example: PHP 8.4 and Git.

<a id="toast"></a>**Toast**: a short message in the corner of the window. Example: a small message that fades after a few seconds in the corner of the window.

<a id="tray"></a>**Tray**: the notification-area icon; PenDevo can keep running there when the window is closed. Example: close the window, and the PenDevo icon stays by the clock with a menu to open the window or quit.

<a id="trial-load"></a>**Trial load**: loading a file into a temporary database first to see that it works. Example: before replacing `shop`, PenDevo loads `shop.sql` into a temporary database; if that fails, `shop` stays as it was.

<a id="uac"></a>**UAC**: the Windows prompt that asks for administrator rights. Example: the Windows prompt that asks whether you allow the app to make changes.

<a id="url-rewriting"></a>**URL rewriting**: how a URL that is not a file is answered. Example: Laravel sends it to `index.php`.

<a id="vc-runtime"></a>**VC++ runtime (Redistributable)**: Microsoft libraries some builds need. Example: Apache needs the 2015–2022 one.

<a id="version-list"></a>**Version list**: the versions of a component that PenDevo can install, kept in PenDevo until you press **Check for new versions**. Example: a new PHP release shows in the PHP list after a check has found it.

<a id="vite-hmr-public-hot"></a><a id="vite"></a><a id="hmr"></a><a id="public-hot"></a>**Vite / HMR / `public/hot`**: the dev server and its hot reload; Laravel writes `public/hot` while Vite runs. Example: while `npm run dev` runs in a Laravel project, `public/hot` exists and pages load their assets from Vite.

<a id="watch-script"></a>**Watch script**: a `package.json` script that builds your CSS again each time you save a source file. Example: `npm run watch` turns your `.scss` files into `style.css`; **Add to On start** makes PenDevo run it while the project runs. See [The watch script](projects.md#live-reload-watch-script).

<a id="web-proxy"></a>**Web proxy**: the one Nginx on port 80 that sends each domain to its project. Example: `shop.localhost` goes to port 8080.

<a id="web-root"></a>**Web root**: the folder the web server serves. Example: `public`.

<a id="wp-home-wp-siteurl"></a><a id="wp-home"></a><a id="wp-siteurl"></a>**WP_HOME / WP_SITEURL**: WordPress settings for its address; PenDevo adds them to `wp-config.php`. Example: `define( 'WP_HOME', 'https://shop.test' );` in `wp-config.php` keeps WordPress on the address you opened.

<a id="x64-x86"></a><a id="x64"></a><a id="x86"></a>**x64 / x86**: 64-bit and 32-bit builds. Example: PHP 5.6 offers x86 by default.

<a id="xdebug"></a>**Xdebug**: PHP's step debugger; PenDevo downloads the DLL for you. Example: listens on port 9003.

