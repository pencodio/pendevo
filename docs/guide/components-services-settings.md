# Components, services, Terminal PATH, the tray and Settings

This page covers the parts of PenDevo that belong to no single project or database: the [builds](README.md#build) you install, the [services](README.md#service) that are not databases, the [Terminal PATH](README.md#terminal-path), the [tray](README.md#tray) and **Settings**. Words in a [glossary](README.md#glossary) link are explained there, each with an example. For the first install, see [Getting started](getting-started.md#first-start).

<a id="components"></a>
## Components

A [component](README.md#component) is a program that PenDevo installs for you or that you copy in, such as PHP, Nginx, MySQL or Node.js. One installed copy of it is a [build](README.md#build). Every build lives in its own folder under `<data>\bin\<component>`, for example `bin\php\php-8.4.16-nts-Win32-vs17-x64` (see the [data folder](README.md#data-folder)). The **Components** page lists the builds that are installed. The versions you can still install are in the dialog **Install component**, described [below](#install-and-remove).

![The Components page](images/components.png)

Under the title the page says "Installed on this PC, in `<data>\bin` · 21 builds · 1.3 GB".

**The tabs.** On the left are **All** and one tab for each component: PHP, Apache, Nginx, MySQL, MariaDB, Redis, PostgreSQL, MongoDB, Meilisearch, Node.js, Bun, Mailpit, Composer, Adminer, cloudflared and Git. A number on a tab counts its rows. A red number beside it counts the builds that [need attention](#needs-attention-in-components). The **MongoDB** tab also lists MongoDB Shell and MongoDB Database Tools, which PenDevo installs by itself when MongoDB needs them (see [MongoDB](databases.md#mongodb)). The CA bundle (the list of certificate authorities that PHP trusts) has no tab.

**The search box** reads "Find a component or version, e.g. php 8.4 or 24.11". Every word you type must appear in the component name, the version or the folder name. With no match the table says "No build matches “text”."

**The buttons.** **+ Install component** (top right) opens the install dialog on the tab you are in. **Check for new versions** asks the official sources for new versions (see [Check for new versions](#check-for-new-versions)). Under the tabs, **Open bin\php** (**Open bin** on **All**) opens that folder in Explorer, and **Rescan** looks at the folder again, for builds that you copied there by hand. While it works the button reads **Scanning…**. Copying builds in by hand is the subject of [Adding by hand](adding-by-hand.md). On a tab, a grey line also says "Copy an unzipped PHP build into `bin\php` and press Rescan; it is picked up with its folder name as is." For PHP it adds "Copy only the PHP folder (e.g. `xampp\php`), not all of xampp."

**The table** has three columns and two buttons on each row:

| Column | What it shows |
|---|---|
| **Folder** | The folder name. Under it the version and the build words, for example "8.4.16 · NTS x64" ([NTS](README.md#nts-ts) is the thread-safety kind of PHP build, [x64](README.md#x64-x86) the 64-bit kind). "—" means the version is not known. |
| **Used by** | The projects, database instances and the Web proxy that use the build, for example "shop, blog". It also says "Terminal PATH" for a build that new terminals find (see [Terminal PATH](#terminal-path)), and "Adminer (open now)" for the Adminer that is running. Git adds "project terminals" on its newest build. A build that nothing uses says "no projects yet"; Git says "not used"; an Adminer build says "opens from Databases" (the newest one) or "not used · only the newest opens". |
| **Size** | The size of the folder. |

Before "Used by" a build can carry small chips: **added by hand** (you copied the folder in), **end of life** (the version no longer gets fixes, from PenDevo's list of end-of-life dates) and **folder name says {version}** (the folder name names another version than the program reports).

Each row ends with a folder button (**Open folder**, which opens that build's folder in Explorer) and **Remove**. **Remove** is greyed out while a project, an instance or the Web proxy uses the build; hover it to see who ("Used by shop, mysql-8.4"). The grey line under the table says the same: "Remove deletes the build folder and is greyed out while a project, an instance or the Web proxy uses it; hover it to see who."

**How the rows are grouped.** A title row names each group: **PHP 8.4** for a PHP series, the component name for the others. A download that is running comes first under **INSTALLING · 1**, with a bar, the step, the percent and **Cancel**. Builds that PenDevo cannot use come next, under **NEEDS ATTENTION · 2** on a red background. Under the builds of a PHP series sits one more row, **Xdebug 3.4**.

<a id="xdebug-row"></a>**The Xdebug row.** [Xdebug](README.md#xdebug) is PHP's step debugger. Its DLL is installed on demand from a project's **PHP** tab (see [Xdebug](projects.md#xdebug)) into the PHP build, and one DLL serves every build of the series. The row says who uses it: "on in shop, blog", "shared by every 8.4 build", "in 1 of 2 PHP 8.4 builds" or "off in every project". Its **Remove** deletes the Xdebug DLL from every PHP build of that series. PenDevo refuses while a project has Xdebug on: "Xdebug is on in {projects}. Turn it off there first." On success: "Xdebug removed from PHP 8.4."

**Empty pages.** A tab with no build says "No PHP builds yet. Install one, or copy an unzipped build into bin\php and press Rescan." With nothing installed, **All** says "Nothing installed yet. Press + Install component."

<a id="needs-attention-in-components"></a>
### Builds that need attention

A folder under `bin` that PenDevo cannot use goes under **NEEDS ATTENTION** on a red background. Its **Used by** column says why:

| Text | What it means | What to do |
|---|---|---|
| **Not recognised:** {reason}, for example "no php-cgi.exe inside" | PenDevo does not know what the folder is, or it is the wrong folder for this component (for example MariaDB in the `mysql` folder). | The row has no **Remove** button. Use the folder button, then fix or delete the folder in Explorer, and press **Rescan**. |
| **Can’t run:** needs {runtime} {x64} · **Get it** | A [Visual C++ runtime](README.md#vc-runtime) that the build needs is not installed. Hover the text to see the missing DLL. | **Get it** opens Microsoft's download page. Install the runtime, then press **Rescan**. |
| **Version unknown:** it did not say its version | The build runs but does not report a version, and the folder name has none. | Rename the folder so that it holds the version (for example `php-8.3.14`), then press **Rescan**. |
| **Missing:** no {main program} inside | The folder is there but its main program (for example `php-cgi.exe`) is not. | Install the build again, or **Remove** the folder. |

The same cases, and how to fix a hand-added build, are in [Adding by hand](adding-by-hand.md). PenDevo looks again only at folders that changed since the last look. **Rescan** looks at all of them.

<a id="install-and-remove"></a>
## Install and remove builds

Press **+ Install component**. The dialog **Install component** opens.

![The Install component dialog](images/install-component.png)

- **The tabs on the left** are the components. MongoDB Shell and MongoDB Database Tools are not offered: PenDevo installs their newest release itself when MongoDB needs it.
- **The search box** ("Find a version") filters the list by what you type. When it filters, the header adds "4 of 17 builds match “5.6”".
- **The list** starts with a grey header that names the source and when the version list was checked, for example "windows.php.net · checked today 09:12". It shows "never checked" before the first check. Older releases come under the source's archive: "windows.php.net archives", or "…, releases and archives" when both are listed. Rows are grouped by series ("PHP 8.4", "Node.js 24"). A series that no longer gets fixes says so in its title: "PHP 5.6 · end of life since 2018" for PHP, "Node.js 18 · end of life" for the others.
- **Each row** has a round button, the version, the build words ("NTS x64"), a grey note on the right and, for a version that is already installed, an **Installed** chip. The note says "current release" for the newest of a series, "archives" for an archived one, or a name that the source gives (for Node.js the code name of a long-term-support line, such as "Hydrogen"). You cannot pick a version that is installed.
- **The footer** says "Pick a version to install." until you pick one. Then it says "Goes to `bin\php\php-8.4.16-nts-Win32-vs17-x64`; no project changes." and the button reads **Install PHP 8.4.16**. **Close** closes the dialog.

If a tab has no versions, the list says "No versions listed. Press Check for new versions on the Components page."

Where each list comes from:

| Component | Source |
|---|---|
| PHP | windows.php.net |
| Apache | apachelounge.com |
| Nginx | nginx.org |
| MySQL | dev.mysql.com |
| MariaDB | mariadb.org |
| PostgreSQL | enterprisedb.com |
| MongoDB | downloads.mongodb.org |
| Node.js | nodejs.org |
| Composer | getcomposer.org |
| Redis, Bun, Mailpit, Adminer, cloudflared, Git, Meilisearch | GitHub releases |

**Before you install.** For some builds a box appears under the list.

![An old PHP build: the box "Old build: check before you install"](images/install-component-old-build.png)

- A white-on-amber line **Checksum** appears when the source publishes no [SHA-256](README.md#sha-256) for the build. Either "Only SHA-1 is published (`sha1sum.txt`). PenDevo checks it, then runs `php -n -v`." (a SHA-1 is an older and weaker checksum; PHP's own site publishes only that for its old builds) or "No SHA-256 is published for this build. PenDevo checks the zip opens and that `php-cgi.exe` reports 8.4.16." (the program's name differs per component).
- The box **Old build: check before you install** appears for a build that may not work: "Needs **Visual C++ 2012 Redistributable (x86)**. Not found on this PC; PHP will not start without it." with the button **Open Microsoft download page**; "x86 build: 32-bit integers, files over 2 GB unsupported."; "No security fixes since 2018." (a PHP series that is past its end of life).
- For PHP, when the CA bundle is not installed, a tick box **Install the CA bundle too, so cURL and HTTPS work** is on. It installs `cacert.pem`, the list of certificate authorities that PHP's cURL and HTTPS functions trust.

**What happens when you press Install.** PenDevo downloads only after you press the button, and only over HTTPS (also after a redirect). Then it works in this order, and each step shows in the row under **INSTALLING**:

1. **Downloading** into a temporary folder, `bin\<component>\.tmp-<name>`. If the server sends nothing for 30 seconds, the download fails. The **HTTP proxy for downloads** of [Settings](#settings-ports-and-network) is used when it is set.
2. **Checking SHA-256** (or SHA-1 for the old builds above). A file that does not match is deleted.
3. **Unpacking.** A file path that leaves the folder is refused, and so is an archive that unpacks to far more than any build needs.
4. **Checking**: PenDevo runs the build's program once ("does it run?").
5. PenDevo writes a small file `pendevo.json` into the folder and renames the folder to its final name. Only now does the build appear in the table.

You can press **Cancel** at every step. A cancelled or failed install leaves no folder: the temporary folder is deleted. Closing the dialog does not stop a download: it goes on, and its row and **Cancel** are on the Components page. Two downloads of the same build run one after the other: the second says "Waiting for another download of this build". A toast says "PHP 8.4.16 installed." or "PHP 8.4.16 failed. {message}".

![The install running, with Cancel](images/install-component-installing.png)

The messages of an install that fails:

| Message | When | How to get past it |
|---|---|---|
| {url} answered with HTTP {status}. Try again later, or check for new versions. | The server refused the download. | Wait, or press **Check for new versions** and install again. |
| Cannot download {url}: {message}. Check the internet connection and try again. | The network failed. | Check the connection and install again. |
| Cannot download {url}: the server sent nothing for 30 seconds. Check the internet connection and try again. | The server stalled. | Install again. |
| The HTTP proxy for downloads ({proxy}) is not a valid address. Fix it in Settings › Ports and network. | The proxy field holds something PenDevo cannot read. | Fix it in [Settings › Ports and network](#settings-ports-and-network). |
| {url} sent more than the expected {size}, so the download was stopped and deleted. Try again later, or check for new versions. | The file is much bigger than the version list says. | Check for new versions, then install again. |
| The download {file} is damaged or not the expected file ({algorithm} {actual}, expected {expected}). Try again; if it keeps failing, check for new versions. | The checksum does not match. | Install again. |
| Cannot unpack {archive}: {message}. Try the install again. | The archive is damaged. | Install again. |
| {archive} unpacks to more than {size}, far more than any build needs, so it was not installed. … | A zip bomb guard: an archive may unpack to at most 50 times its size (at least 1 GB). | Check for new versions, then install again. |
| {archive} contains an unsafe path ({entry}); it was not installed. | A file in the archive would leave the install folder. | Report it; do not install that build. |
| {program} does not run: {message} | The build was unpacked but its program fails. | Install the [Visual C++ runtime](README.md#vc-runtime) if the build is old, then install again. |
| {kind} {version} is not in the catalog. Check for new versions first. | A version that PenDevo's list does not have. | Press **Check for new versions**. |

<a id="remove"></a>**Remove a build.** **Remove** on a row deletes the build's folder at once, with no question. PenDevo deletes a folder only when you press it. If the build is on the Terminal PATH, that row goes to **None** ("PHP is off the Terminal PATH."). If it is the Adminer that is open, Adminer is stopped first. Success: "{folder} removed." The refusals:

| Message | When | How to get past it |
|---|---|---|
| {folder} is not in the {component} folder any more. | You removed it in Explorer first. | Press **Rescan**. |
| {folder} is used by {names}. Switch them to another build first. | A project, an instance or the Web proxy uses it. | Change their build (see [Change versions](projects.md#change-versions)), then remove. |
| {folder} cannot be removed while {task} runs. Wait for it to end or cancel it, then try again. | An Xdebug download or a PECL extension install writes into that PHP build. | Wait or cancel it. |

<a id="git-component"></a>
### Git

**Git** installs Git for Windows (the newest release; **Check for new versions** also offers the two lines before it, marked end of life). Pick it on [Terminal PATH](#terminal-path) to make `git` the one new terminals run, ahead of another Git on your user PATH. Only its `cmd` folder goes on PATH, so Git's own Unix tools such as `find` and `sort` stay out of the way of Windows' own. PenDevo also makes the folder `<data>\path\bin`, which leads to Git's `bin` folder with `bash.exe`. It is not on PATH; it is there so that programs such as Claude Code find Git Bash next to `git`. Project terminals always get the newest installed Git. PenDevo leaves out a few compiler libraries of the download (about 226 MB, which no Git program loads) and keeps Git's HTML manual, so `git help <command>` works. PenDevo does not write your `~/.gitconfig` or your stored credentials.

<a id="check-for-new-versions"></a>
## Check for new versions

PenDevo keeps a [version list](README.md#version-list) of the builds it can install. It does not look at the internet by itself: you press **Check for new versions**, or `pendevo components refresh` does it, or a command needs a version that the list does not have yet. All sources are read at the same time. The button reads "Checking… 5 of 14" while it works, and a **Cancel** link appears beside it.

![Checking for new versions](images/components-checking.png)

14 sources are read online: PHP, Node.js, Bun, Composer, Redis, Mailpit, Adminer, cloudflared, Git, MariaDB, MongoDB, Meilisearch, MongoDB Shell and MongoDB Database Tools. The lists of Apache, Nginx, MySQL and PostgreSQL are built into PenDevo, so they are not read online. You can add versions of your own in a file, `catalog.extra.json`: see [Adding by hand](adding-by-hand.md).

While a source is read, its tab shows a spinner. When it is done, the tab shows a blue pill such as **2 new** (versions that were not in the list before) until you open the tab. When a source cannot be read, the tab shows a warning mark, and its page shows an amber box with **Try again**.

![A source that could not be read](images/components-check-failed.png)

The box says "Could not check MariaDB versions: {reason}". Hover the tab to read the same text. **Try again** reads only the failed sources. A toast ends the check: "Checked 14 sources: 5 new versions." or "Checked MariaDB versions: no new versions." When a source failed: "Checked 14 sources: 3 new versions; could not check MariaDB. Open its tab to see why and try again."

Some sources list only the newest patch of a few older lines (Node.js, Bun, MariaDB, MongoDB, Git and Meilisearch offer them as archived releases). Composer, MongoDB Shell and MongoDB Database Tools offer only their newest release. A list that was read is kept until the next check.

<a id="services"></a>
## Services

The **Services** page ("Shared services that are not databases.") has two cards: the Web proxy and Mailpit. Databases, Redis and the other database-like [services](README.md#service) are on **Databases** (see [Databases](databases.md)).

![The Services page](images/services.png)

Each card has a coloured dot, the name, a state tag, a summary line and a tick box **Start when PenDevo opens**. The tag is **Not installed**, **Running**, **Starting**, **Waiting** (it waits for its turn in the [start order](README.md#start-order)), **Stopping**, **Crashed** or **Stopped**. Every card has **Log** (see [Service logs](#service-logs)). **Start** is greyed out while the program is not installed or a start or stop is under way.

<a id="web-proxy"></a>
### Web proxy

The [Web proxy](README.md#web-proxy) is one Nginx that listens on `127.0.0.1` and sends each project's address, such as `shop.localhost`, to the right project. It needs the Nginx component: without it the tag says **Not installed** and the card says "Nginx is not installed (Components)". If you start it anyway: "The Web proxy needs Nginx. Install it in Components."

The summary reads like "Listens on `127.0.0.1:80` · `*.localhost` · 4 routes · Nginx 1.30.8, reloaded 2 min ago". A route is one project address. The port and the suffix come from [Settings › Web and domains](#settings-web-and-domains).

| Button | What it does |
|---|---|
| **Start** / **Stop** | Starts or stops the proxy. While it is stopped, no project address opens. |
| **Log** | Opens the proxy's log. |
| **Config** | Opens the proxy's config folder in Explorer. PenDevo writes these files; do not edit them. |
| **Reload** | Applies the routes again. Needed only if you think the proxy is out of step. It is greyed out unless the proxy runs. |
| **Open localhost** | Opens `http://localhost:80/` (`https://` when [Local HTTPS](#local-https) is on). It is greyed out unless the proxy runs. |

**How routes change.** Every change (a project created, renamed or deleted, a [share](projects.md#sharing) started) goes into one queue. PenDevo waits 200 ms to gather changes, writes all the files and tests them once with `nginx -t`. Only when the test passes does it reload the running proxy. A failed test puts the old files back, so the proxy and the files on disk always match.

**Pages and restarts.** http://localhost/ shows a page that lists your projects. When you open the address of a stopped project, the proxy shows a start page that starts the project (see [Start on first visit](projects.md#start-on-first-visit)). How the proxy treats WebSockets, timeouts and redirects for one project is on the [Proxy tab](projects.md#proxy-tab). If Nginx crashes, PenDevo restarts it by itself, up to 3 times in 60 seconds.

**Start when PenDevo opens.** The tick box starts the proxy when PenDevo opens. A project that you start also starts the proxy when it is not running.

| Message | When | How to get past it |
|---|---|---|
| The Web proxy needs Nginx. Install it in Components. | You started the proxy with no Nginx build. | Install Nginx on [Components](#install-and-remove). |
| The Web proxy did not start. Port 80 is in use by httpd.exe (PID 7120). Stop it, or pick another Web proxy port in Settings › Web and domains. | Another program listens on the port; the message names it and its PID. | Stop that program, or change **Web proxy port** in [Settings](#settings-web-and-domains) and press **Save**. |
| The Web proxy did not start. Port 80 is in use by Windows (HTTP.sys, PID 4): IIS or another Windows web service holds it; netsh http show servicestate lists them. Stop it, or pick another Web proxy port in Settings › Web and domains. | A Windows web service (IIS, World Wide Web Publishing, or another program that uses HTTP.sys) holds the port. | Run `netsh http show servicestate` in a terminal to see which one, and stop it (for IIS, stop the World Wide Web Publishing service), or change **Web proxy port**. |
| The Web proxy did not start. {message} | Nginx refused to start; the message is Nginx's own. | Open **Log**. |
| The Web proxy kept its old config. {message} | A reload failed the `nginx -t` test. | Read the message, then press **Reload**. |
| Port 80 on [::1] is used by {program}, so the Web proxy listens on 127.0.0.1 only. Programs that try [::1] first, such as Node 18, cannot open .localhost domains until it is free and the proxy restarts. | A program already uses the IPv6 loopback address (`[::1]`) of the port. | Stop that program, then restart the proxy. The proxy still works for browsers. |

"Web proxy reloaded." is the success toast of **Reload**. If **Save** in Settings changes the port or the Nginx build while the proxy runs, the change applies after you stop and start it.

<a id="mailpit"></a>
### Mailpit

[Mailpit](README.md#mailpit) catches the mail that your projects send, so none of it leaves your computer. It is a small mail server with an inbox you read in the browser. PHP's `mail()` function and any program that sends mail by SMTP (the protocol that sends mail) reach it; PenDevo sets `mail()` up for you in each project's `php.ini`.

The summary reads "Catches mail from PHP mail() and SMTP · SMTP `127.0.0.1:1025` · inbox `:8025` · 3 messages". The two ports are set in [Settings › Ports and network](#settings-ports-and-network).

| Button | What it does |
|---|---|
| **Start** / **Stop** | Starts or stops Mailpit. |
| **Restart** | Starts it again; also switches to the build you picked. Shown while it runs. |
| **Log** | Opens its log. |
| **Open inbox** | Opens `http://127.0.0.1:8025/` in the browser. Greyed out unless Mailpit runs. |

![The Build line on the Mailpit card](images/services-mailpit-build.png)

**Build.** The line **Build** picks which installed Mailpit build runs. **Newest installed** is the default. A pick is saved at once, and the card says "Applies on the next start." Use **Restart** to apply it. With no build installed, install one on [Components](#install-and-remove).

| Message | When | How to get past it |
|---|---|---|
| Mailpit is not installed. Install it in Components. | You pressed **Start** with no build. | Install Mailpit. |
| Mailpit did not start. {message} | A port is taken, or the program failed. | Open **Log**. Change the port in [Settings](#settings-ports-and-network) if another program holds it. |

<a id="service-logs"></a>
### Service logs

**Log** opens a dialog named **Web proxy log** or **Mailpit log**. The line under the title reads "Mailpit 1.29.0 · SMTP `127.0.0.1:1025` · running since 09:12". Below it is the output of the program, with the same buttons as a project log: **Follow new lines** (the view jumps to new lines), **Clear view** (clears the view only; the file stays), **Open file** and **Show in folder**. With no log yet it says "No log yet. Start the service to see its output here."

![The service log](images/service-log.png)

<a id="terminal-path"></a>
## Terminal PATH

A project runs the builds it has picked. A terminal that you open yourself, outside PenDevo, knows none of that: it runs whatever `php` or `node` Windows finds first on your PATH (the list of folders Windows searches for commands). The **Terminal PATH** page lets you choose which PenDevo builds those terminals and editors find. The page says: "The builds your own terminals and editors find, outside PenDevo. PenDevo puts `<data>\path` on your PATH once; switching a version never edits PATH again."

![The Terminal PATH page](images/terminal-path.png)

Under the title, a line reminds you: "Terminals and editors that are already open keep the old PATH. Reopen them after a change."

**How it works.** PenDevo makes the folder `<data>\path`. In it, each command group has its own folder: a [junction](README.md#junction) (a folder that points to another folder) that leads to the build you pick. Composer is a small script, `composer.cmd`, in `<data>\path\shims`; it runs on the PHP of the **PHP** row. PenDevo adds these folders to your [user PATH](README.md#system-path-user-path) once. After that, picking another version only moves a junction, so PATH is not written again. When no row is set, PenDevo takes its folders off your PATH again. PenDevo never writes the system PATH by itself.

**The table** has one row for each command group:

| Row | Commands |
|---|---|
| **PenDevo command** | `pendevo` (see [The pendevo command](#the-pendevo-command)) |
| **PHP** | `php` |
| **Composer** | `composer` |
| **Node.js** | `node`, `npm`, `npx`, `corepack` (`corepack` only when the build has it) |
| **Bun** | `bun`, `bunx` |
| **MySQL or MariaDB** | `mysql`, `mysqldump`, `mysqladmin` |
| **PostgreSQL** | `psql`, `pg_dump`, `pg_restore` |
| **Redis** | `redis-cli` |
| **cloudflared** | `cloudflared` |
| **Git** | `git`, `gitk`, `git-gui`, `scalar` (only the `cmd` folder of Git, see [Git](#git-component)) |

For each row, the list in the column **BUILD** holds **None** and every installed build of that component. **None** is the start. The column **NEW TERMINALS RUN** shows what a new terminal finds today: a chip and the full path of the program.

| Chip | What it means |
|---|---|
| **PenDevo** (green) | New terminals run the PenDevo build you picked. |
| **Not found in new terminals** (grey) | The row is **None** and no program of that name is on your PATH. |
| **Not from PenDevo** (grey) | The row is **None** and another program of that name, whose path is shown, is on your PATH. PenDevo leaves it alone. |
| **System PATH wins** (red) | You picked a build, but a program of the same name is in a folder of the *system* PATH, which Windows reads before your user PATH. A red box under the row names the folder and has the button **Remove from system PATH…**. |
| **Another folder wins** (amber) | A program of the same name is on your *user* PATH before PenDevo's folders. An amber box has the button **Put PenDevo first**, which moves PenDevo's folders to the front of your user PATH. |

**Remove from system PATH…** takes the folder off the *system* PATH. Windows asks you to allow it (a [UAC](README.md#uac) prompt, the question "Do you want to allow this app to make changes?"), because only an administrator may change the system PATH. While Windows waits, the button reads **Waiting for Windows…**. If you decline, nothing changes. You can also do it by hand: Windows › Edit the system environment variables. The program that was in that folder is not deleted.

**Notes under a row.**

- PHP: "This build has a php.ini of its own; PenDevo left it alone and terminals use it." When you pick a PHP build, PenDevo writes a `php.ini` next to its `php.exe` for terminals, with the usual extensions, the CA bundle, no memory limit (Composer needs a lot) and your PHP time zone. Its first line says it is PenDevo's and that PenDevo writes it again each time you pick that PHP. To keep your own settings, delete the first line. PenDevo then leaves the file alone. Projects never read this file: every project has its own `php.ini`.
- Composer: "Composer needs PHP on the Terminal PATH too." in amber, when Composer is picked and the **PHP** row is **None**.
- Node.js: PenDevo gives each Node.js build its own folder for global npm packages (`npm install -g`), as in projects. It writes this once and leaves an `npmrc` that exists alone.

**Messages.**

| Message | When | How to get past it |
|---|---|---|
| New terminals now run {build} for {commands}. Terminals and editors that are already open keep the old PATH until they are reopened. | You picked a build. | Open a new terminal. |
| {row} is off the Terminal PATH. | You picked **None**, or removed the build. | None needed. |
| {row} was taken off the Terminal PATH: its build is not installed any more. | You deleted the build in Explorer and pressed **Rescan**. | Pick another build. |
| That {row} build is not installed any more. | The build was gone when you picked it. | Press **Rescan** on Components and pick again. |
| {file} is your own file, so PenDevo left it alone. PHP in terminals reads it. | The PHP build has its own `php.ini`. | None needed. |
| Cannot read your PATH: {error} / Cannot change your PATH: {error} | Windows refused to read or write the user PATH (for example a policy locks it). | Fix the cause the message names, then pick again. |
| Terminal PATH now points to the new PenDevo folder. Reopen terminals and editors. | You moved the data folder, so PenDevo repaired your PATH. | Reopen terminals. |
| {folder} was removed from the system PATH. Terminals that are already open keep the old PATH. | **Remove from system PATH…** worked. | Open a new terminal. |
| {folder} was not removed from the system PATH. {message} | You declined the Windows prompt, or it failed. | Try again, or edit it by hand. |
| {folder} is not on the system PATH any more. / There is no system PATH. | Someone removed it first. | The page refreshes. |

<a id="the-pendevo-command"></a>
### The pendevo command

The first row, **PenDevo command**, has a switch (**Off** / **On**). Turned on, it puts `pendevo` on your PATH, so you can drive PenDevo from any terminal (`pendevo start shop`, `pendevo db list`). PenDevo copies `pendevo-cli.exe` to `<data>\path\pendevo\pendevo.exe` and adds that folder. The copy is made again after an update. [The pendevo command](README.md#the-pendevo-command) is described in [command.md](command.md).

| Message | When | How to get past it |
|---|---|---|
| New terminals now run pendevo. Terminals and editors that are already open keep the old PATH until they are reopened. | You turned the switch on. | Open a new terminal. |
| The pendevo command is off the Terminal PATH. | You turned the switch off. | None needed. |
| {file} is missing next to pendevo.exe, so the pendevo command cannot be turned on. Put it back from the PenDevo download. | `pendevo-cli.exe` is not beside `pendevo.exe`. | Put the file back. The row also says "pendevo-cli.exe is missing next to pendevo.exe, so the copy on PATH is not updated." when the command is on. |
| PenDevo cannot tell where it runs from, so the pendevo command cannot be turned on. | Windows did not tell PenDevo its own file name. | Restart PenDevo. |
| The pendevo command on PATH could not be updated: {error} | The copy in `<data>\path\pendevo` could not be written. A copy that a running command uses is renamed to `.old` first and removed at a later start. | Close terminals that run `pendevo`, then restart PenDevo. |

The command talks to the running PenDevo through a Windows pipe (a private channel between two programs). When it cannot reach this PenDevo, the row shows a chip and a **Try again** button:

| Chip | What it means | How to get past it |
|---|---|---|
| **Cannot reach PenDevo** (red) | Another Windows account opened the pipe before PenDevo started. The command refuses to talk to it, so it cannot reach this PenDevo. A toast also says "Another Windows account holds the pipe of the pendevo command, so the command cannot reach PenDevo." with a button that opens this page. | Sign that account out or restart Windows, then press **Try again**. |
| **Reaches another PenDevo** (amber) | Another PenDevo of yours answers the command, and the box names its program. The command works on that one, not on this one. | Close it, then press **Try again**. |
![The pipe is taken by another account](images/terminal-path-pipe-taken.png)

<a id="copy-ai-rules"></a>
### Copy AI rules

At the bottom of the page: "For AI coding tools: copy the rules for using `pendevo` and paste them into CLAUDE.md, AGENTS.md or the tool's own instructions." **Copy AI rules** puts a short text on the clipboard that teaches an AI coding tool (such as Claude Code) to drive PenDevo with the `pendevo` command. The button reads **Copied** for a moment. Paste the text into the instruction file of your project. Nothing is written for you.

<a id="the-tray"></a>
## The tray and closing PenDevo

The [tray](README.md#tray) is the row of small icons at the right end of the Windows taskbar (it may sit behind the arrow **^**). PenDevo puts an icon there. Hold the pointer over it to read a line such as "PenDevo · 2 projects running · 1 crashed".

<a id="closing-the-window"></a>
### Closing the window

Settings › General › **When the window is closed** decides what the close button (the **X**) does:

| Choice | What happens |
|---|---|
| **Ask each time** (the start) | If something runs, the dialog **Quit PenDevo?** opens. If nothing runs, PenDevo quits. |
| **Keep running in the tray** | The window hides. PenDevo and everything it runs stay up. The first time in a session, Windows shows the notice "PenDevo is still running: Your projects and services keep running. Click the PenDevo icon to open it again, or right-click it to quit." If Windows gave PenDevo no tray icon, this choice acts like **Ask each time**. |
| **Stop everything and quit** | PenDevo stops everything and quits, with no question. |

![The dialog Quit PenDevo?](images/quit-pendevo.png)

**Quit PenDevo?** lists what still runs, such as "shop", "mysql-8.4 · :3307" or "Web proxy". The text reads "These are still running. Quitting stops them first; MySQL may take a few seconds to shut down. In the tray they keep running." Work that is under way is listed too, with what quitting does to it: for example "Creating project shop · cancelled on quit" or "Setting up HTTPS: waiting for Windows…".

- **Stop all and quit** stops every project and service, then quits.
- **Keep running in the tray** hides the window. It shows only when the tray is available.
- **Cancel** closes the dialog and keeps PenDevo open.
- The tick box **Don't ask again (change it in Settings › General)** saves your answer in the setting above.

<a id="stopping-services"></a>
After **Stop all and quit**, the window turns into **Stopping services**: "PenDevo stops every project and service before it closes, so MySQL shuts down cleanly." The list **Waiting for** shows what is still stopping. PenDevo closes when the list is empty.

![Stopping services](images/stopping-services.png)

After 2 minutes the view adds the text "This takes longer than 2 minutes. Close anyway ends what is left at once: a database checks its files on its next start, and a data folder that was being made is made again." and the button **Close anyway**.

![The Close anyway button after 2 minutes](images/stopping-services-limit.png)

**The tray menu.** A left click on the icon shows the window (it does what the bold line **Open PenDevo** does). A right click opens the menu. A tick marks a running project or service.

![The tray menu with Projects open](images/tray-menu.png)

| Item | What it does |
|---|---|
| **Open PenDevo** | Shows the window. |
| **Projects** | One line for each project, with its state ("shop", "blog · crashed", "docs · in a terminal"). Each opens a small menu: **Open in browser**, **Restart** and **Stop** for a running project; **Start** for a stopped one; **Open PenDevo** for the others. |
| **Services** | Each database instance and Mailpit, with **Start**, **Restart** and **Stop**. The Web proxy is not in this menu; use **Services** in the window. |
| **Stop all projects** | Stops every running project. It is greyed out when none runs. |
| **Quit PenDevo** | Stops everything and quits. |

While PenDevo loads, the menu has only **Open PenDevo**, a greyed **Loading…** and **Quit PenDevo**. While the window is hidden, each error that PenDevo would show as a [toast](#toasts-and-shortcuts) is also shown as a Windows notice.

<a id="orphans-and-leftovers"></a>
### Orphans and leftovers

Two words that PenDevo uses for programs that outlive it:

- A [leftover](README.md#orphan-leftover) is a service that the *previous* PenDevo session left running (for example PenDevo crashed or you chose **Close anyway**), such as `mysqld.exe` of an instance.
- An [orphan](README.md#orphan-leftover) is a program from PenDevo's `bin` folder that runs outside PenDevo and outside any terminal, for example a `php.exe` whose project no longer exists.

When PenDevo opens and finds leftovers, the dialog **Services still running** says "These services were left running by the previous PenDevo session. Re-attach keeps them running under PenDevo; Stop ends them." Each one is listed with its PID (the number Windows gives a running program). **Re-attach** takes them over, [re-attaching](README.md#re-attach) them so that PenDevo can stop them again, and **Stop** ends them. Closing the dialog does the same as **Re-attach**.

![The dialog Services still running](images/leftovers.png)

To look for orphans yourself, open Settings › General › Editor and logs and click **Clean up orphans**. The dialog **Clean up orphans** shows "Looking for processes…", then either "No orphan processes: every program from PenDevo's bin folder that runs belongs to PenDevo or a terminal." or "These programs from PenDevo's bin folder run outside PenDevo and outside any terminal. Stop all ends them and the processes below them." with the name, the PID and the program's path. **Stop all** ends them; **Close** leaves them.

![The dialog Clean up orphans](images/orphans.png)

<a id="toasts-and-shortcuts"></a>
### Toasts and keyboard shortcuts

A [toast](README.md#toast) is a small message that appears at the bottom right of the window and fades away, such as "Web proxy reloaded." Up to four are shown at once. A coloured dot shows the kind, and the **X** (**Dismiss**) closes one.

![Toasts: info, success, warning and error](images/toasts.png)

| Kind | Dot | How long it stays |
|---|---|---|
| Info, success | grey, green | 5 seconds |
| Warning | amber | 8 seconds |
| Error | red | Until you dismiss it |

While the window is behind other windows, a new error also flashes PenDevos button on the taskbar until you bring the window forward. A warning or an error has a copy icon that copies the report of the toast. An error that comes from a crashed service has the buttons **View log** and **Restart**; a service left over from an earlier session has **Stop**; a toast about a new backup has **Show in folder**; some toasts have **Open Settings**.

| Keys | What they do |
|---|---|
| **Ctrl+S** | Saves the project page or **Settings**. It always works. |
| **Ctrl+N** | Opens **New project**. It works when Nginx is installed, no dialog is open and no text field has focus. |
| **Ctrl+F** | Goes to **Projects** and focuses the search box. |
| **Ctrl+L** | Opens the **Logs** tab of the project page you are on. |
| **Esc** | Closes the open popup or dialog, or goes back from a project page to **Projects**. |

<a id="settings"></a>
## Settings

**Settings** has the line "Apply to the whole app. Project settings live in each project." and four tabs: **General**, **New projects**, **Web and domains** and **Ports and network**. All four share one **Save** and one **Reset** at the top right.

- You edit a draft. Nothing changes until you press **Save** (or `Ctrl+S`). A toast says "Settings saved."
- **Reset** throws away your edits and shows the saved values. It is greyed out until you change something.
- A blue dot beside a tab name means that tab has edits. A red dot means that tab has a wrong field.
- A wrong field greys out **Save**. A red line beside the buttons names the tab and the field, for example "Web and domains: the HTTPS port must differ from the Web proxy port."

![A wrong field: the red dot and the red line](images/settings-ports-and-network.png)

**Changed elsewhere.** The settings can also change while you edit them (from the tray, from another page or from the `pendevo` command). The amber box **Changed elsewhere while you were editing** lists each field that changed, for example "New projects › PHP 8.3.14 → 8.4.15". **Keep my edits** keeps your draft. **Load the new values** replaces your draft. If you press **Save** over a change that you have not seen, PenDevo refuses: "The settings changed elsewhere (another page, the tray or the pendevo command) while this change was made, so it was not saved. Look at the new values, then save again."

![The box Changed elsewhere while you were editing](images/settings-changed-elsewhere.png)

Some choices are not on this page, because their own pages save them: the Terminal PATH rows ([Terminal PATH](#terminal-path)), **Start when PenDevo opens** and the Mailpit build ([Services](#services)), the folded groups of **Databases**, and the view of **Projects**. **Save** never changes them.

<a id="settings-files"></a>
The settings are in the file `settings.json` in the data folder. If you break it by hand, PenDevo says "{path} is not valid: {message}. Fix the file, or delete it to go back to the defaults." Other file messages are "Cannot read {path}: {source}" and "Cannot write {path}: {source}".

<a id="settings-general"></a>
### General

![The General tab](images/settings.png)

| Field | What it does | Start value |
|---|---|---|
| **Data folder** | Shows where PenDevo keeps its files (see [Getting started](getting-started.md#data-folder)). It cannot be changed here: "Default: next to `pendevo.exe`, created on first start if missing. Moving the data folder comes with a later version; a new projects folder applies to new projects." | next to `pendevo.exe` |
| **Projects folder** | Where new projects are made (see [Rules when you create a project](projects.md#rules-folder)). A new folder applies to new projects; existing projects stay where they are. | `www` in the data folder |
| **Restart projects that were running when PenDevo closed** | The tick box starts again, when PenDevo opens, the projects that were running when it closed (see [Start order](projects.md#start-order)). | off |
| **When the window is closed** | **Ask each time**, **Keep running in the tray** or **Stop everything and quit** (see [Closing the window](#closing-the-window)). | **Ask each time** |
| **Terminal** | The terminal that **Open terminal here** and a project's **Terminal window** use: **Auto (pwsh 7 → PowerShell → cmd)**, **PowerShell 7 (pwsh)**, **Windows PowerShell** or **cmd**. The hint says "Used by Open terminal here. Auto found {terminal}." (or "nothing yet"). A choice that is not known falls back to **Auto**. | **Auto** |
| **Editor for code and logs** | The program that opens project folders (**Open in editor**) and log files. Empty uses the Windows default program. | empty |
| **Max size of one log file (MB)** | A log over this size is rotated while it runs; two old files are kept. See [Logs](projects.md#logs). | 20 |

Under **Parked folders** are the folders that PenDevo watches for projects: the box **Park the projects folder**, **+ Add folder** and a **Remove** button on each added folder. They are described in [Parked folders](projects.md#parked-folders).

Under **Editor and logs** are four links: **Open PenDevo log** (the file `logs\pendevo.log`), **Show logs folder**, **Copy diagnostics** (a text for a bug report, with no passwords, no environment values and no database names; see [Troubleshooting](troubleshooting.md#where-the-logs-are)) and **Clean up orphans** (see [Orphans and leftovers](#orphans-and-leftovers)).

<a id="settings-updates"></a>
Under **Updates** are **Installed version** ("PenDevo {version}"), **Check for updates**, the tick box **Check for updates once a day** (on at first; "Nothing is downloaded until you click Update and restart.") and, when there is a newer release, the box with **Update and restart**, **Skip this version** and **Release page**. The steps and the screenshots are in [Updates](getting-started.md#updates). The line under **Installed version** reads "Not checked yet.", "Checked {when}: this is the newest version." or "Checked {when}: PenDevo {version} is available." When a check fails, it reads "Cannot check for updates: {reason}":

| Reason | When | How to get past it |
|---|---|---|
| GitHub could not be reached ({detail}). Check the internet connection and try again. | You are offline, or a firewall or a timeout stops the request. | Check the connection. If you use a proxy for downloads, see [Ports and network](#settings-ports-and-network). |
| GitHub has limited how often this PC may ask. Try again in an hour. | Too many requests came from your address (HTTP 403 or 429). | Wait an hour. |
| GitHub answered with HTTP {status}. Try again later. | GitHub failed. | Try later. |
| PenDevo {version} has no pendevo-manifest.json, so it cannot be installed from PenDevo. See its release page. | The release lacks the manifest file. | Use **Release page** and update by hand. |
| PenDevo {version} cannot be installed: {file} is {size} bytes, its manifest says {size}. | The file of the release is not the size that its manifest names. | Use **Release page** and update by hand. |
| PenDevo cannot write to its own folder, {folder} ({error}). Move the PenDevo folder to a place you can write to (for example D:\PenDevo), or download the new version from the release page and replace the files by hand. | PenDevo's folder is not writable, so it cannot replace its files. | Move the folder, or update by hand. |
| The check was cancelled. | You pressed **Cancel**. | None needed. |

<a id="settings-new-projects"></a>
### New projects

![The New projects tab](images/settings-new-projects.png)

**Default builds** are what the dialog **New project** and `pendevo create` propose. Each shows an installed build by its folder name, with its version and kind on the right (for example "8.3.14 · NTS x64"). A project keeps the build it was made with; see [Versions and builds](projects.md#versions-and-builds).

| Field | What it does |
|---|---|
| **PHP** | The PHP build for new PHP projects. |
| **Web server** | **Apache** or **Nginx**, for new PHP projects. |
| **Node.js** | The Node.js build for new Node.js projects, and the one suggested for a PHP project that has a `package.json`. |
| **Apache version**, **Nginx version** | The build of the web server above. |
| **Bun** | A Bun build, or **Newest**. |

**PHP defaults (each project can override)** are the starting values of a new project's **PHP** tab (see [PHP tab](projects.md#php-tab)). A project can change each of them.

| Field | Start value | Rule |
|---|---|---|
| **memory_limit** | `512M` | A size such as `512M` or `1G`. |
| **upload_max_filesize** | `128M` | A size such as `512M` or `1G`. |
| **max_execution_time** | `300` | Seconds; `0` means no limit. |
| **date.timezone** | `UTC` | A time zone name such as `Europe/Paris`; it cannot be empty. |
| **display_errors** | ticked | Shows PHP errors in the page. |

The same `date.timezone` goes into the `php.ini` that PenDevo writes for [Terminal PATH](#terminal-path).

<a id="settings-web-and-domains"></a>
### Web and domains

![The Web and domains tab](images/settings-sharing.png)

**Web proxy and domains**

| Field | What it does | Start value |
|---|---|---|
| **Web proxy port** | The port of the [Web proxy](#web-proxy). It must be a number from 1 to 65535. Saving another port restarts a running proxy on it; projects keep running. A port that another program uses, or a change while a project is shared, is refused and nothing is saved. | 80 |
| **Proxy Nginx** | The Nginx build the proxy runs. It shows the build and its version. | the newest installed |
| **Domain suffix** | The ending of every project's address. Changing it opens a confirmation that lists each rename; every project moves to the new suffix, the proxy reloads and projects are not restarted. | `.localhost` |

The rules for the suffix, the list of suffixes that PenDevo accepts, and the line **DNS for .test** with its **Windows rule** are in [The domain suffix](projects.md#the-domain-suffix). A suffix other than `.localhost` needs a rule in Windows that sends its names to PenDevo's own DNS server, which listens on `127.0.0.1:53`. The group shows "Windows rule: set up. Browsers and tools find *.{suffix}.", "Windows rule: missing. *.{suffix} does not resolve until it is set up.", "Windows rule: set up for {other} — set it up again for .{suffix}." or "Windows rule: could not be read." and "PenDevo's DNS server answers on 127.0.0.1:53." or "PenDevo's DNS server is not running." Setting up or removing the rule asks Windows once (a UAC prompt).

<a id="dns-rule"></a>
**The DNS rule.** A [DNS rule](README.md#dns-rule) tells Windows to ask PenDevo for names that end in your suffix. It is made once for each suffix. See [The domain suffix](projects.md#the-domain-suffix) for the steps.

<a id="local-https"></a>
**Local HTTPS.** The group has the field **HTTPS port** (443 at first; it must differ from the **Web proxy port**), **Set up HTTPS** and **Remove**. While HTTPS is on and the proxy runs, saving another port reloads the proxy, and a port that another program uses is refused. Setting it up, the certificate authority, **Renew** and the messages are in [Local HTTPS](projects.md#local-https).

<a id="sharing-settings"></a>
**Sharing.** The group says "Share in a project's ··· menu puts it on the internet through cloudflared. A quick link needs no account. Connect Cloudflare to share on your own domain: log in, pick the domain, and PenDevo creates one tunnel for this computer." It needs the cloudflared component ("Sharing needs cloudflared." with **Install cloudflared**). **Connect Cloudflare** opens Cloudflare's login page in your browser ("Waiting for you to log in and pick a domain in the browser…"; **Open the login page** opens it again). When it is done, the group says "Connected: tunnel pendevo-desktop on example.com." **Disconnect** stops the shares on your own domain and deletes the tunnel. If Cloudflare does not tell which domain you picked, type it and press **Save domain**. The steps and the messages are in [Sharing](projects.md#sharing).

<a id="settings-ports-and-network"></a>
### Ports and network

![The Ports and network tab](images/settings-ports-and-network.png)

**Port ranges (first port tried).** Each field is the number from which PenDevo looks for a free port when it makes something new. A port that a project or an instance already has stays (see [Ports](projects.md#rules-ports)). Each must be a number from 1 to 65535.

| Field | Start value | Used for |
|---|---|---|
| **Project web servers** | 8080 | The backend port of a PHP project. |
| **Node apps** | 3000 | The app port of a Node.js or Bun project. |
| **PHP FastCGI** | 9100 | One port for each PHP worker. |
| **MySQL and MariaDB** | 3307 | New MySQL and MariaDB instances. |
| **PostgreSQL** | 5433 | New PostgreSQL instances. |
| **MongoDB** | 27018 | New MongoDB instances. |
| **Redis** | 6380 | New Redis instances. |
| **Meilisearch** | 7701 | New Meilisearch instances. |
| **Mailpit SMTP / inbox** | 1025 / 8025 | The two ports of [Mailpit](#mailpit), with a slash between them. |

**Network.** **HTTP proxy for downloads** is the address of a proxy that your network needs, for example `http://proxy.example:8080`. Leave it empty to connect directly. It is used for downloads of builds, version lists and the update. A value that PenDevo cannot read gives "The HTTP proxy for downloads ({proxy}) is not a valid address. Fix it in Settings › Ports and network." when a download starts.

**The messages of a wrong field.** The message names the tab and the field.

| Message | When | How to get past it |
|---|---|---|
| {name} is not a port (1 to 65535). | A port field holds a word, or a number that is out of range. | Type a number from 1 to 65535. |
| the HTTPS port must differ from the Web proxy port. | The two ports on **Web and domains** are equal. | Change one. |
| The settings were not saved: port 8080 is in use by {program} (PID {pid}). Pick another Web proxy port. | Another program uses the new port. The message ends with "HTTPS port" when that field is the wrong one. | Pick a free port, or stop that program, and press **Save** again. |
| The settings were not saved: a shared project uses Web proxy port 80. Stop sharing, then change the port. | The tunnel of a share goes to the old port. | Stop sharing, then press **Save** again. |
| Mailpit needs two ports: SMTP / inbox, for example 1025 / 8025. | The Mailpit field has no `/`. | Type two ports with a slash. |
| {name} is a size such as 512M or 1G. | **memory_limit** or **upload_max_filesize** holds something else. | Type for example `512M`. |
| max_execution_time is a number of seconds (0 for no limit). | The field holds something else. | Type a number. |
| date.timezone is empty; UTC is a safe choice. | The field is empty. | Type `UTC` or your zone. |
| Max size of one log file is a number of MB, at least 1. | The log size is `0` or not a number. | Type a number, 1 or more. |
